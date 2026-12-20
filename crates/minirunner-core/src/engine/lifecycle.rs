//! Shared control loop for the Rune and CLI. Never hold the engine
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
        let mut snapshot: Snapshot =
            serde_json::from_slice(&fs::read(self.work_root.join("snapshot.json")).ok()?).ok()?;
        let now = crate::timeutil::now_unix();
        if snapshot
            .queue_sampled_at
            .and_then(|t| now.checked_sub(t))
            .is_none_or(|age| age > 60)
        {
            snapshot.hosted_jobs = None;
            snapshot.local_queued = None;
        }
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
    mut client: Result<GithubClient<T>, String>,
    sample: Sample,
) -> Result<Option<(RouterPayload, PublishReason)>, String> {
    let lock = || fleet.lock().map_err(|e| e.to_string());
    let workers = lock()?.workers.clone();
    let mut events = Vec::new();
    let mut errors = Vec::new();
    let repos = &config.github.repositories;
    let pooled = !repos.is_empty();
    let scan_single = config.github.scope == crate::config::Scope::Repo && config.router.enabled;
    if (pooled || scan_single) && config.onboarding_completed {
        if let Ok(api) = &mut client {
            let scan = {
                let mut e = lock()?;
                if e.draining || e.manual_pause {
                    None
                } else if !pooled {
                    Some(config.github.target.clone())
                } else {
                    Some(e.pool.scan(repos))
                }
            };
            if let Some(repo) = scan {
                api.target(&repo);
                let mut labels = runner_labels(&config.local_label(), WorkerOs::Linux);
                if config.runners.container_platform == "linux/amd64" {
                    labels[2] = "X64".into();
                }
                let sampled_at = crate::timeutil::now_unix();
                let observed = match tokio::time::timeout(
                    std::time::Duration::from_secs(8),
                    api.queue_sample(&labels),
                )
                .await
                {
                    Ok(Ok(sample)) => Some(sample),
                    Ok(Err(err)) => {
                        errors.push(format!("{repo}: {err}"));
                        None
                    }
                    Err(_) => {
                        errors.push(format!("{repo}: queue scan timed out"));
                        None
                    }
                };
                lock()?.pool.observe(repo, observed, sampled_at);
            }
        } else {
            lock()?.pool.invalidate();
        }
    }
    for w in &workers {
        let Some(reg) = &w.registration else { continue };
        if reg.scope != config.github.scope
            || (reg.target != config.github.target && !repos.contains(&reg.target))
        {
            return Err("Drain runners before changing the GitHub target".into());
        }
        let mut busy = None;
        if let Ok(api) = &mut client {
            api.target(&reg.target);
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
        if pooled {
            for w in &workers {
                if events
                    .iter()
                    .any(|ev| matches!(ev,JobEvent::Start{worker_id,..} if worker_id==&w.id))
                {
                    if let Some(reg) = &w.registration {
                        engine.pool.suppress(&reg.target);
                    }
                }
            }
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
            let dir = lock()?.work_root.clone();
            if pooled {
                if let Some(reg) = &w.registration {
                    if w.job_started_unix.is_some() || hook_status(w).is_some() {
                        let stamp = |name: &str| {
                            fs::symlink_metadata(
                                w.work_dir
                                    .with_file_name("hooks")
                                    .join("claimed")
                                    .join(name),
                            )
                            .ok()?
                            .modified()
                            .ok()?
                            .duration_since(UNIX_EPOCH)
                            .ok()
                            .map(|d| d.as_secs().clamp(w.started_unix.min(now), now))
                        };
                        let start = stamp("job")
                            .or(w.job_started_unix)
                            .unwrap_or(w.started_unix);
                        let end = stamp("finished").unwrap_or(now);
                        if let Err(e) = lock()?.pool.record(
                            &dir,
                            &reg.target,
                            Some((&w.id, end.saturating_sub(start))),
                        ) {
                            errors.push(e.to_string());
                        }
                    }
                }
            }
            let root = dir.join(&w.id);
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
            Ok(mut api) => {
                let dir = lock()?.work_root.clone();
                for repo in repos {
                    if let Err(e) = lock()?.pool.record(&dir, repo, None) {
                        errors.push(e.to_string());
                    }
                }
                for w in workers {
                    if !lock()?.workers.iter().any(|live| live.id == w.id) {
                        if let Some(reg) = w.registration {
                            api.target(&reg.target);
                            if let Err(e) = api.unregister(reg.runner_id).await {
                                errors.push(e.to_string());
                            }
                        }
                    }
                }
                let requests = if pooled {
                    let available = outcome
                        .directive
                        .max_concurrent()
                        .saturating_sub(lock()?.workers.len() as u32);
                    vec![WorkerOs::Linux; available as usize]
                } else {
                    outcome.requested
                };
                for os in requests {
                    let target = if pooled {
                        let mut e = lock()?;
                        let workers = e.workers.clone();
                        let Some(repo) = e.pool.choose(&config.github, &workers, now) else {
                            break;
                        };
                        repo
                    } else {
                        config.github.target.clone()
                    };
                    api.target(&target);
                    if let Err(e) = register(fleet, config, &api, os, &target).await {
                        errors.push(format!("{target}: {e}"));
                        if !pooled {
                            break;
                        }
                        lock()?.pool.suppress(&target);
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
    if pooled {
        let payload = engine.build_payload(
            now,
            outcome.directive.accept_jobs() && !engine.manual_pause && !engine.draining,
        );
        engine.last_payload = payload.clone();
        if !config.router.enabled {
            return Ok(None);
        }
        return Ok(engine
            .planner
            .plan(&payload, now, engine.force_sync, false)
            .map(|reason| (payload, reason)));
    }
    if (engine.manual_pause || engine.draining)
        && outcome
            .publish
            .as_ref()
            .is_some_and(|(payload, _)| payload.free_slots > 0)
    {
        return Ok(Some(engine.sync_payload(crate::timeutil::now_unix())));
    }
    Ok(outcome.publish)
}

async fn register<T: HttpTransport>(
    fleet: &Mutex<Fleet>,
    config: &Config,
    api: &GithubClient<T>,
    os: WorkerOs,
    target: &str,
) -> Result<(), String> {
    let lock = || fleet.lock().map_err(|e| e.to_string());
    if os == WorkerOs::Macos && !lock()?.runner_script.is_file() {
        return Err("Install the macOS actions-runner distribution first".into());
    }
    let (group, organization) = api.private_target().await.map_err(|e| e.to_string())?;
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
        target: target.to_owned(),
        runner_id,
        organization,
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

    struct QueueApi;
    #[async_trait::async_trait]
    impl HttpTransport for QueueApi {
        async fn send(&self, req: HttpRequest) -> Result<HttpResponse, GithubError> {
            let repo = if req.url.contains("/test/one") {
                "one"
            } else {
                "two"
            };
            let data = if req.url.contains("status=queued") {
                serde_json::json!({"workflow_runs":[{"id":33}]})
            } else if req.url.contains("status=in_progress") {
                serde_json::json!({"workflow_runs":[]})
            } else if req.url.contains("/runs/33/jobs") {
                serde_json::json!({"jobs":[
                    {"id":1,"status":"queued","labels":["minirunner-linux","ARM64"]},
                    {"id":2,"status":"queued","labels":["minirunner-linux","X64"]},
                    {"id":3,"status":"queued","labels":["ubuntu-latest"]},
                    {"id":4,"status":"in_progress","labels":["minirunner-linux"]},
                    {"id":5,"status":"in_progress","labels":["ubuntu-latest"]},
                    {"id":6,"status":"queued","labels":["blacksmith-2vcpu-ubuntu-2404"]},
                    {"id":7,"status":"in_progress","labels":["blacksmith-2vcpu-ubuntu-2404"]},
                    {"id":8,"status":"completed","labels":["ubuntu-latest"]},
                    {"id":9,"status":"in_progress","labels":["self-hosted","ubuntu-latest"]}
                ]})
            } else if req.url.ends_with("/generate-jitconfig") {
                let request: serde_json::Value = serde_json::from_str(&req.body.unwrap()).unwrap();
                serde_json::json!({"encoded_jit_config":"mock","runner":{"id":if repo=="one"{1}else{2},"name":request["name"]}})
            } else if req.url.contains("/actions/runners/") {
                assert!(req.url.ends_with(if repo == "one" { "/1" } else { "/2" }));
                serde_json::json!({"status":"offline"})
            } else {
                assert!(req.url.ends_with(&format!("/repos/test/{repo}")));
                serde_json::json!({"private":true,"visibility":"private"})
            };
            Ok(HttpResponse {
                status: 200,
                body: data.to_string(),
            })
        }
    }

    #[tokio::test]
    async fn provider_limits_require_complete_fresh_samples() {
        let api = GithubClient::new(
            QueueApi,
            GithubEndpoint::new(Scope::Repo, "test/one"),
            2000.,
        );
        let labels = runner_labels("minirunner-linux", WorkerOs::Linux);
        let mut cfg = Config::default();
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "test/one".into();
        cfg.github.repositories = vec![cfg.github.target.clone(), "test/two".into()];
        cfg.router.github_max_concurrent = Some(5);
        cfg.router.blacksmith_max_concurrent = Some(4);
        let root = tempfile::tempdir().unwrap();
        let mut fleet = Fleet::new(
            cfg,
            CommandSpawner::default(),
            OnDemandJit,
            root.path().to_owned(),
        )
        .unwrap();
        let sample = api.queue_sample(&labels).await.unwrap();
        assert_eq!(sample.local, 1);
        let jobs = sample.hosted.unwrap();
        assert_eq!((jobs.github.queued, jobs.github.running), (1, 1));
        assert_eq!((jobs.blacksmith.queued, jobs.blacksmith.running), (1, 1));
        fleet.pool.observe("test/one".into(), Some(sample), 10);
        assert_eq!(fleet.capacity(10).github, Some(0));
        fleet.pool.observe(
            "test/two".into(),
            Some(api.queue_sample(&labels).await.unwrap()),
            20,
        );
        assert_eq!(fleet.capacity(20).github, Some(1));
        assert_eq!(fleet.capacity(20).sampled_at, Some(10));
        fleet.now_hint = 20;
        let snap = fleet.snapshot();
        assert_eq!(snap.local_queued, Some(2));
        assert_eq!(snap.queue_sampled_at, Some(10));
        assert_eq!(fleet.capacity(20).blacksmith, Some(0));
        assert_eq!(fleet.capacity(71).github, Some(0));
        fleet.pool.observe("test/one".into(), None, 21);
        assert_eq!(fleet.capacity(21).github, Some(0));
        fleet.config.router.github_max_concurrent = None;
        assert_eq!(fleet.capacity(21).github, None);
    }

    #[tokio::test]
    async fn demand_is_scoped_deduplicated_and_shares_one_cap() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut cfg = Config::default();
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "test/one".into();
        cfg.github.repositories = vec![cfg.github.target.clone(), "test/two".into()];
        cfg.onboarding_completed = true;
        cfg.cache.root_dir = root.join("cache").display().to_string();
        let docker = root.join("docker");
        fs::write(&docker,"#!/bin/sh\ncase \"$*\" in *'container ls'*) echo running;; *) echo container-id;; esac\n").unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let fleet = Mutex::new(
            Fleet::new(
                cfg.clone(),
                CommandSpawner {
                    docker_bin: docker.display().to_string(),
                },
                OnDemandJit,
                root.join("work"),
            )
            .unwrap(),
        );
        let _lock = fleet.lock().unwrap().acquire().unwrap();
        for i in 1..=4 {
            let api = GithubClient::new(
                QueueApi,
                GithubEndpoint::new(Scope::Repo, "test/one"),
                2000.,
            );
            assert!(cycle(&fleet, &cfg, Ok(api), Sample::healthy(i))
                .await
                .unwrap()
                .is_none());
            let engine = fleet.lock().unwrap();
            assert!(engine.last_error.is_none(), "{:?}", engine.last_error);
            assert_eq!(engine.workers.len(), i.min(2) as usize);
            assert_eq!(engine.snapshot().free_slots, 2 - i.min(2) as u32);
        }
        let engine = fleet.lock().unwrap();
        assert_eq!(
            engine.workers[0].registration.as_ref().unwrap().target,
            "test/one"
        );
        assert_eq!(
            engine.workers[1].registration.as_ref().unwrap().target,
            "test/two"
        );
        let paths = engine.active_cache_paths();
        assert_ne!(paths[0], paths[1]);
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
