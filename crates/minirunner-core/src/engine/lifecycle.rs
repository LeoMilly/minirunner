//! Shared control loop for the native host and Tauri. Never hold the engine
//! mutex across GitHub requests. Only the owner of the supervisor lock runs it.
use super::*;
use crate::github::{GithubApi, GithubClient, HttpTransport, JitRequest};
use crate::runner::{hook_status, CommandSpawner, OnDemandJit, Registration};
use std::fs::{self, File};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Fleet = Engine<CommandSpawner, OnDemandJit>;

impl Fleet {
    pub fn acquire(&mut self) -> Result<File, String> {
        let lock =
            File::create(self.work_root.join(".supervisor.lock")).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| {
            format!("MiniRunner supervisor already running or lock unavailable: {e}")
        })?;
        let _ = fs::remove_file(self.work_root.join("snapshot.json"));
        let path = self.work_root.join("fleet.json");
        if path.try_exists().map_err(|e| e.to_string())? {
            let mut saved: Vec<Worker> =
                serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            for worker in &mut saved {
                if !worker.id.starts_with("mr-")
                    || !worker
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    || worker.work_dir != self.work_root.join(&worker.id).join("_work")
                    || worker.registration.is_none()
                {
                    return Err("invalid saved worker".into());
                }
                worker.state = WorkerState::Pending;
            }
            self.workers = saved;
        }
        self.manual_pause = self.work_root.join("paused").exists();
        Ok(lock)
    }

    pub fn begin_shutdown(&mut self) {
        self.draining = true;
    }

    pub fn publish_snapshot(&self) -> std::io::Result<()> {
        let temp = self.work_root.join("snapshot.tmp");
        fs::write(&temp, serde_json::to_vec(&self.snapshot())?)?;
        fs::rename(temp, self.work_root.join("snapshot.json"))
    }

    pub fn daemon_snapshot(&self) -> Option<Snapshot> {
        let lock = File::open(self.work_root.join(".supervisor.lock")).ok()?;
        if !matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            return None;
        }
        let snapshot: Snapshot =
            serde_json::from_slice(&fs::read(self.work_root.join("snapshot.json")).ok()?).ok()?;
        Some(snapshot)
    }

    pub fn reload_controls(&mut self, config: Config) -> Result<bool, String> {
        self.manual_pause = self.work_root.join("paused").exists();
        if config == self.config {
            return Ok(false);
        }
        self.check_transition(&config)?;
        self.apply_config(config).map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub fn check_transition(&self, config: &Config) -> Result<(), String> {
        if !self.workers.is_empty()
            && (self.config.github != config.github
                || self.config.runners.os_mode != config.runners.os_mode
                || self.config.local_label() != config.local_label()
                || self.config.cache_root() != config.cache_root()
                || !config.onboarding_completed)
        {
            return Err("Pause and wait for all runners to exit before changing the target, labels, OS or cache".into());
        }
        Ok(())
    }

    fn persist(&self) -> std::io::Result<()> {
        let tmp = self.work_root.join("fleet.tmp");
        fs::write(&tmp, serde_json::to_vec(&self.workers)?)?;
        fs::rename(tmp, self.work_root.join("fleet.json"))
    }

    fn observe_worker(&mut self, id: &str, remote: Option<bool>, events: &mut Vec<JobEvent>) {
        let Some(w) = self.workers.iter_mut().find(|w| w.id == id) else {
            return;
        };
        let hook = hook_status(w);
        if hook.is_some() || remote == Some(true) {
            if matches!(w.state, WorkerState::Idle | WorkerState::Pending) {
                events.push(JobEvent::Start {
                    worker_id: id.into(),
                    job_name: hook
                        .map(|h| h.0)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "GitHub Actions".into()),
                });
            }
        } else if matches!(w.state, WorkerState::Pending | WorkerState::Idle) {
            w.state = if remote == Some(false) {
                WorkerState::Idle
            } else {
                WorkerState::Pending
            };
        }
    }
}

pub async fn cycle<T: HttpTransport>(
    fleet: &Mutex<Fleet>,
    config: &Config,
    client: Result<GithubClient<T>, String>,
    sample: Sample,
) -> Result<Option<(RouterPayload, PublishReason)>, String> {
    let lock = || fleet.lock().map_err(|e| e.to_string());
    let workers = lock()?.workers.clone();
    let mut events = Vec::new();
    let mut errors = Vec::new();
    for w in &workers {
        let Some(reg) = &w.registration else { continue };
        if reg.scope != config.github.scope || reg.target != config.github.target {
            return Err("Drain runners before changing the GitHub target".into());
        }
        let mut busy = None;
        if let Ok(api) = &client {
            if matches!(w.state, WorkerState::Idle | WorkerState::Pending)
                && hook_status(w).is_none()
            {
                match api.runner_busy(reg.runner_id, &w.id).await {
                    Ok(status) => busy = status,
                    Err(e) => errors.push(e.to_string()),
                }
            }
        }
        lock()?.observe_worker(&w.id, busy, &mut events);
    }
    let now = crate::timeutil::now_unix();
    let outcome = {
        let mut engine = lock()?;
        if engine.config() != config {
            return Ok(None);
        }
        let result = engine.tick(TickInput {
            now,
            sample,
            events,
        });
        engine.persist().map_err(|e| e.to_string())?;
        result
    };
    errors.extend(outcome.errors);
    for w in &workers {
        if !lock()?.workers.iter().any(|live| live.id == w.id) {
            let root = lock()?.work_root.join(&w.id);
            if let Err(e) = fs::remove_dir_all(root) {
                errors.push(e.to_string());
            }
            if config.github.scope == crate::config::Scope::Org {
                let _ = fs::remove_dir_all(config.cache_root().join(format!("ephemeral-{}", w.id)));
            }
        }
    }
    if config.onboarding_completed {
        match client {
            Err(e) => errors.push(e),
            Ok(api) => {
                for w in workers {
                    if !lock()?.workers.iter().any(|live| live.id == w.id) {
                        if let Some(reg) = w.registration {
                            if let Err(e) = api.unregister(reg.runner_id).await {
                                errors.push(e.to_string());
                            }
                        }
                    }
                }
                for os in outcome.requested {
                    if let Err(e) = register(fleet, config, &api, os).await {
                        errors.push(e);
                        break;
                    }
                }
            }
        }
    }
    let mut engine = lock()?;
    engine.last_error = if errors.is_empty() {
        None
    } else {
        Some(errors.join("; "))
    };
    if engine.manual_pause || engine.draining {
        if outcome
            .publish
            .as_ref()
            .is_some_and(|(payload, _)| payload.free_slots > 0)
        {
            return Ok(Some(engine.sync_payload(crate::timeutil::now_unix())));
        }
    }
    Ok(outcome.publish)
}

async fn register<T: HttpTransport>(
    fleet: &Mutex<Fleet>,
    config: &Config,
    api: &GithubClient<T>,
    os: WorkerOs,
) -> Result<(), String> {
    let lock = || fleet.lock().map_err(|e| e.to_string());
    if os == WorkerOs::Macos && !lock()?.runner_script.is_file() {
        return Err("Install the macOS actions-runner distribution first".into());
    }
    let group = api.private_group().await.map_err(|e| e.to_string())?;
    let name = format!(
        "mr-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let mut labels = runner_labels(&config.local_label(), os);
    if os == WorkerOs::Linux && config.runners.container_platform == "linux/amd64" {
        labels[2] = "X64".into();
    }
    let request = JitRequest {
        name: name.clone(),
        labels: labels.clone(),
        runner_group_id: group,
        work_folder: "_work".into(),
    };
    let jit = api
        .generate_jitconfig(&request)
        .await
        .map_err(|e| e.to_string())?;
    let runner_id = jit.runner_id.ok_or("missing runner id")?;
    let reg = Registration {
        scope: config.github.scope,
        target: config.github.target.clone(),
        runner_id,
    };
    let result = {
        let mut engine = lock()?;
        if engine.config() != config
            || engine.manual_pause
            || engine.draining
            || jit.runner_name.as_deref() != Some(&name)
        {
            Err("JIT request no longer matches configuration".into())
        } else {
            match engine.launch(
                name.clone(),
                os,
                crate::timeutil::now_unix(),
                labels,
                jit.encoded_jit_config,
                Some(reg),
            ) {
                Ok(worker) => {
                    engine.workers.push(worker);
                    return engine.persist().map_err(|e| e.to_string());
                }
                Err(e) => {
                    let _ = fs::remove_dir_all(engine.work_root.join(&name));
                    Err(e.to_string())
                }
            }
        }
    };
    api.unregister(runner_id).await.map_err(|e| e.to_string())?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Scope;
    use crate::github::{GithubEndpoint, GithubError, HttpRequest, HttpResponse};
    use std::os::unix::fs::PermissionsExt;

    struct FakeApi;
    #[async_trait::async_trait]
    impl HttpTransport for FakeApi {
        async fn send(&self, req: HttpRequest) -> Result<HttpResponse, GithubError> {
            let body = match req.method.as_str() {
                "GET" if req.url.ends_with("/repos/test/private") => {
                    serde_json::json!({"private":true,"visibility":"private"})
                }
                "POST" => {
                    let request: serde_json::Value =
                        serde_json::from_str(&req.body.unwrap()).unwrap();
                    assert_eq!(request["labels"][3], "Linux");
                    serde_json::json!({"encoded_jit_config":"secret-test-value","runner":{"id":123,"name":request["name"]}})
                }
                "DELETE" => {
                    return Ok(HttpResponse {
                        status: 204,
                        body: String::new(),
                    })
                }
                other => panic!("unexpected {other} {}", req.url),
            };
            Ok(HttpResponse {
                status: 200,
                body: body.to_string(),
            })
        }
    }
    fn api() -> Result<GithubClient<FakeApi>, String> {
        Ok(GithubClient::new(
            FakeApi,
            GithubEndpoint::new(Scope::Repo, "test/private"),
            2000.,
        ))
    }

    #[tokio::test]
    async fn recover_busy_worker_drain_and_wait_for_confirmed_exit() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut config = Config::default();
        config.github.scope = Scope::Repo;
        config.github.target = "test/private".into();
        config.onboarding_completed = true;
        config.cache.root_dir = root.join("cache").display().to_string();
        let docker = root.join("docker");
        fs::write(
            &docker,
            r#"#!/bin/sh
case "$*" in
  *"container ls"*) echo running ;;
  *"run -d"*) echo container-id ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let open = || {
            Fleet::new(
                config.clone(),
                CommandSpawner {
                    docker_bin: docker.display().to_string(),
                },
                OnDemandJit,
                root.join("work"),
            )
            .unwrap()
        };
        let fleet = Mutex::new(open());
        let owner = fleet.lock().unwrap().acquire().unwrap();
        assert!(open().acquire().is_err());
        cycle(&fleet, &config, api(), Sample::healthy(1))
            .await
            .unwrap();
        let w = fleet.lock().unwrap().workers[0].clone();
        assert_eq!(w.state, WorkerState::Pending);
        assert_eq!(fleet.lock().unwrap().snapshot().free_slots, 0);
        assert!(!fs::read_to_string(root.join("work/fleet.json"))
            .unwrap()
            .contains("secret-test-value"));
        let hook = w.work_dir.with_file_name("hooks/start.sh");
        assert!(std::process::Command::new(hook)
            .env("GITHUB_JOB", "build")
            .status()
            .unwrap()
            .success());
        fleet.lock().unwrap().pause();
        drop(owner);
        let fleet = Mutex::new(open());
        let _owner = fleet.lock().unwrap().acquire().unwrap();
        cycle(&fleet, &config, api(), Sample::healthy(2))
            .await
            .unwrap();
        {
            let engine = fleet.lock().unwrap();
            assert_eq!(engine.workers.len(), 1);
            assert_eq!(engine.workers[0].state, WorkerState::Draining);
            assert_eq!(engine.workers[0].job_name.as_deref(), Some("build"));
            engine.publish_snapshot().unwrap();
            assert_eq!(open().daemon_snapshot().unwrap().active_slots, 1);
        }
        fs::write(&docker, "#!/bin/sh\nexit 1\n").unwrap();
        cycle(&fleet, &config, api(), Sample::healthy(3))
            .await
            .unwrap();
        assert!(w.work_dir.exists());
        fs::write(&docker, "#!/bin/sh\necho exited\n").unwrap();
        cycle(&fleet, &config, api(), Sample::healthy(4))
            .await
            .unwrap();
        assert!(!w.work_dir.exists());
        assert!(fleet.lock().unwrap().workers.is_empty());
    }
}
