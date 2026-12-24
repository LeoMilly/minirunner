//! Shared control loop for the Rune and CLI. Never hold the engine
//! mutex across GitHub requests. Only the owner of the supervisor lock runs it.
use super::*;
use crate::github::{GithubApi, GithubClient, HttpTransport, JitRequest};
use crate::runner::{hook_status, CommandSpawner, OnDemandJit, Registration};
use std::fs::{self, File};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

mod fixed;

pub type Fleet = Engine<CommandSpawner, OnDemandJit>;

/// A subprocess being spawned concurrently can temporarily inherit the open
/// file description until exec. Release the lock before closing our handle.
#[must_use = "hold the supervisor lock until the control loop exits"]
pub struct SupervisorLock(File);

impl Drop for SupervisorLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Fleet {
    pub fn acquire(&mut self) -> Result<SupervisorLock, String> {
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
                    || !fixed::matches_config(&self.config, worker)
                {
                    return Err("invalid saved worker".into());
                }
                worker.state = WorkerState::Pending;
            }
            self.workers = saved;
        }
        if let Err(error) = self.recover_fixed() {
            self.note_publish_failure(error);
        }
        self.manual_pause = self.work_root.join("paused").exists();
        Ok(SupervisorLock(lock))
    }

    pub fn begin_shutdown(&mut self) {
        self.draining = true;
    }

    pub fn publish_snapshot(&self) -> std::io::Result<()> {
        let temp = self.work_root.join("snapshot.tmp");
        fs::write(&temp, serde_json::to_vec(&self.snapshot())?)?;
        fs::rename(temp, self.work_root.join("snapshot.json"))
    }

    pub fn supervisor_running(&self) -> bool {
        File::open(self.work_root.join(".supervisor.lock"))
            .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }

    pub fn daemon_snapshot(&self) -> Option<Snapshot> {
        if !self.supervisor_running() {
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
        if let Some(decision) = &mut snapshot.free_pool {
            decision.expire(now, snapshot.hosted_jobs.is_some());
        }
        // The UI writes this marker immediately. Keep the active job list
        // while the background process catches up on the next poll.
        let paused = self.work_root.join("paused").exists();
        if paused != snapshot.manual_pause && !snapshot.draining {
            snapshot.manual_pause = paused;
            snapshot.paused = paused
                || snapshot
                    .pause_reason
                    .as_deref()
                    .is_some_and(|s| s != "manual");
            snapshot.free_slots = 0;
        }
        Some(snapshot)
    }

    pub fn reload_controls(&mut self, config: Config) -> Result<bool, String> {
        let paused = self.work_root.join("paused").exists();
        if paused != self.manual_pause && self.config.router.pool_standby {
            self.request_sync();
        }
        self.manual_pause = paused;
        if config == self.config {
            return Ok(false);
        }
        self.check_transition(&config)?;
        self.apply_config(config).map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub fn check_transition(&self, config: &Config) -> Result<(), String> {
        let fixed = self.config.is_fixed() || config.is_fixed();
        let change = self.config.github != config.github
            || self.config.runners.os_mode != config.runners.os_mode
            || self.config.local_label() != config.local_label()
            || self.config.cache_root() != config.cache_root()
            || self.config.runners.linux_runtime != config.runners.linux_runtime
            || !config.onboarding_completed;
        if !change {
            return Ok(());
        }
        // A UI without the daemon lock may have an empty in-memory fleet while
        // the saved listeners are still serving jobs. Never strand those IDs.
        let saved_active = if fixed {
            match fs::read(self.work_root.join("fleet.json")) {
                Ok(data) => !serde_json::from_slice::<Vec<Worker>>(&data)
                    .map_err(|_| "Invalid saved runner state.")?
                    .is_empty(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e.to_string()),
            }
        } else {
            false
        };
        if !self.workers.is_empty() || saved_active {
            return Err("Pause and wait for all runners to exit before changing the target, labels, OS, Docker engine or cache".into());
        }
        Ok(())
    }
}

impl<S: Spawner, J: JitSource> Engine<S, J> {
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
    if config.is_fixed() {
        return Err("Use the fixed runner lifecycle for this repository.".into());
    }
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
                    api.sample_jobs(&labels, config.router.free_pool.is_some()),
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
                    let engine = lock()?;
                    let available = if engine.docker_unavailable {
                        0
                    } else {
                        outcome
                            .directive
                            .max_concurrent()
                            .saturating_sub(engine.workers.len() as u32)
                    };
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
            outcome.directive.accept_jobs()
                && !engine.manual_pause
                && !engine.draining
                && (!config.router.github_auto || engine.last_error.is_none()),
        );
        engine.last_payload = payload.clone();
        if !config.router.enabled
            && !config.router.github_auto
            && !config.router.free_pool.is_some_and(|p| p.hosted())
        {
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
                    {"id":9,"status":"in_progress","labels":["self-hosted","ubuntu-latest"]},
                    {"id":10,"status":"queued","labels":["self-hosted"]},
                    {"id":11,"status":"queued","labels":["SELF-HOSTED"]},
                    {"id":12,"status":"queued","labels":["self-hosted","gpu"]},
                    {"id":13,"status":"in_progress","labels":["self-hosted"]},
                    {"id":14,"status":"queued","labels":[]},
                    {"id":10,"status":"queued","labels":["self-hosted"]}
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
        assert_eq!(api.sample_jobs(&labels, true).await.unwrap().local, 3);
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
    async fn auto_updates_on_pause_resume_and_loss_of_access_without_spawning_idle_workers() {
        struct Quiet;
        #[async_trait::async_trait]
        impl HttpTransport for Quiet {
            async fn send(&self, request: HttpRequest) -> Result<HttpResponse, GithubError> {
                assert_eq!(request.method, "GET");
                assert!(request.url.contains("/actions/runs?"));
                Ok(HttpResponse {
                    status: 200,
                    body: r#"{"workflow_runs":[]}"#.into(),
                })
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "acme/web".into();
        cfg.github.repositories = vec![cfg.github.target.clone()];
        cfg.router.github_auto = true;
        cfg.onboarding_completed = true;
        let fleet = Mutex::new(
            Fleet::new(
                cfg.clone(),
                CommandSpawner::default(),
                OnDemandJit,
                temp.path().to_owned(),
            )
            .unwrap(),
        );
        let lock = fleet.lock().unwrap().acquire().unwrap();
        assert!(fleet.lock().unwrap().supervisor_running());
        for (i, (pause, allow, free)) in [
            (false, true, 2),
            (true, true, 0),
            (false, true, 2),
            (false, false, 0),
        ]
        .into_iter()
        .enumerate()
        {
            {
                let mut e = fleet.lock().unwrap();
                if pause {
                    e.pause();
                } else {
                    e.resume();
                }
            }
            let api = if allow {
                Ok(GithubClient::new(
                    Quiet,
                    GithubEndpoint::new(Scope::Repo, &cfg.github.target),
                    2000.,
                ))
            } else {
                Err("Access denied".into())
            };
            let (payload, reason) = cycle(&fleet, &cfg, api, Sample::healthy(i as u64 + 1))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(payload.free_slots, free);
            assert_eq!(
                reason,
                if i == 0 {
                    PublishReason::Initial
                } else {
                    PublishReason::Change
                }
            );
            let mut e = fleet.lock().unwrap();
            assert!(e.workers.is_empty());
            e.note_publish_success(payload.clone(), payload.updated_at);
            e.publish_snapshot().unwrap();
            assert_eq!(e.daemon_snapshot().unwrap().manual_pause, pause);
        }
        let mut e = fleet.lock().unwrap();
        assert!(e.snapshot().last_error.is_some());
        e.begin_shutdown();
        let offline = e.offline_payload(55);
        assert!(offline.offline && offline.free_slots == 0);
        // Model the interval between fork and exec in another thread.
        let _inherited = lock.0.try_clone().unwrap();
        drop(lock);
        assert!(!e.supervisor_running() && e.daemon_snapshot().is_none());
    }

    #[tokio::test]
    async fn pool_serves_two_plain_jobs_then_routes_only_future_jobs_and_resets_on_pause() {
        use crate::config::FreePool;
        use crate::free_pool::{Check, Checks, BLACKSMITH, GITHUB, LOCAL};
        use crate::timeutil::now_unix;

        struct SelfHostedApi;
        #[async_trait::async_trait]
        impl HttpTransport for SelfHostedApi {
            async fn send(&self, req: HttpRequest) -> Result<HttpResponse, GithubError> {
                if req.url.contains("/runs/33/jobs") {
                    let jobs = (1..=3)
                        .map(|id| {
                            serde_json::json!({
                                "id":id, "status":"queued", "labels":["self-hosted"]
                            })
                        })
                        .collect::<Vec<_>>();
                    return Ok(HttpResponse {
                        status: 200,
                        body: serde_json::json!({"jobs":jobs}).to_string(),
                    });
                }
                if req.url.ends_with("/generate-jitconfig") {
                    let body: serde_json::Value =
                        serde_json::from_str(req.body.as_deref().unwrap()).unwrap();
                    assert!(body["labels"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|label| label == LOCAL));
                }
                QueueApi.send(req).await
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut cfg = Config::default();
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "test/one".into();
        cfg.github.repositories = vec![cfg.github.target.clone()];
        cfg.github.app_organization = Some(true);
        cfg.router.free_pool = Some(FreePool::for_owner(true));
        cfg.onboarding_completed = true;
        cfg.cache.root_dir = root.join("cache").display().to_string();
        let docker = root.join("docker");
        fs::write(&docker, "#!/bin/sh\necho container-id\n").unwrap();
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
        let _owner = fleet.lock().unwrap().acquire().unwrap();
        let now = now_unix();
        let checks = Checks {
            at: now,
            github: Check::Ready,
            blacksmith: Check::Ready,
        };
        fleet.lock().unwrap().set_pool_checks(checks);
        let api = GithubClient::new(
            SelfHostedApi,
            GithubEndpoint::new(Scope::Repo, "test/one"),
            2000.,
        );
        let (payload, _) = cycle(&fleet, &cfg, Ok(api), Sample::healthy(now))
            .await
            .unwrap()
            .unwrap();
        let mut engine = fleet.lock().unwrap();
        assert!(engine.last_error.is_none(), "{:?}", engine.last_error);
        assert_eq!(engine.workers.len(), 2);
        assert_eq!(engine.snapshot().local_queued, Some(3));
        assert_eq!(payload.free_slots, 0);
        assert_eq!(payload.overflow_label, GITHUB);
        assert!(engine.pool_label_is_current(GITHUB, now_unix()));
        assert!(!engine.pool_label_is_current(GITHUB, now_unix() + 61));
        engine.set_pool_checks(Checks {
            github: Check::Exhausted,
            ..checks
        });
        assert_eq!(engine.sync_payload(now_unix()).0.overflow_label, BLACKSMITH);
        engine.pause();
        assert!(!engine.pool_label_is_current(BLACKSMITH, now_unix()));
        assert_eq!(engine.sync_payload(now_unix()).0.overflow_label, LOCAL);
        engine.resume();
        assert_eq!(engine.offline_payload(now_unix()).overflow_label, LOCAL);
        engine.begin_shutdown();
        assert_eq!(engine.sync_payload(now_unix()).0.overflow_label, LOCAL);
    }

    #[tokio::test]
    async fn pooled_outage_skips_jit_registration_and_retries_the_pinned_context() {
        struct ReadOnly;
        #[async_trait::async_trait]
        impl HttpTransport for ReadOnly {
            async fn send(&self, req: HttpRequest) -> Result<HttpResponse, GithubError> {
                assert_eq!(
                    req.method, "GET",
                    "no runner changes while Docker is offline"
                );
                QueueApi.send(req).await
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let mut cfg = Config::default();
        cfg.runners.linux_runtime = crate::config::LinuxRuntime::OrbStack;
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "test/one".into();
        cfg.github.repositories = vec![cfg.github.target.clone()];
        cfg.router.github_auto = true;
        cfg.onboarding_completed = true;
        cfg.cache.root_dir = root.join("cache").display().to_string();
        let docker = root.join("docker");
        fs::write(
            &docker,
            "#!/bin/sh\ntest \"$1 $2\" = '--context orbstack' || exit 1\necho container-id\n",
        )
        .unwrap();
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
        let _owner = fleet.lock().unwrap().acquire().unwrap();
        fleet.lock().unwrap().set_docker_available(false);
        let endpoint = || GithubEndpoint::new(Scope::Repo, "test/one");
        let offline = GithubClient::new(ReadOnly, endpoint(), 2000.);
        let (payload, _) = cycle(&fleet, &cfg, Ok(offline), Sample::healthy(1))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(payload.free_slots, 0);
        {
            let mut e = fleet.lock().unwrap();
            assert!(e.workers.is_empty() && !e.manually_paused());
            assert!(e.snapshot().local_queued.is_some_and(|n| n > 0));
            e.note_publish_success(payload, 1);
            e.publish_snapshot().unwrap();
            assert!(e.daemon_snapshot().unwrap().docker_unavailable);
            e.set_docker_available(true);
        }
        let online = GithubClient::new(QueueApi, endpoint(), 2000.);
        let (payload, _) = cycle(&fleet, &cfg, Ok(online), Sample::healthy(11))
            .await
            .unwrap()
            .unwrap();
        let e = fleet.lock().unwrap();
        assert_eq!(e.workers.len(), 1, "{:?}", e.last_error);
        assert_eq!(payload.free_slots, 1);
        assert!(!e.snapshot().docker_unavailable);
        assert_eq!(e.workers[0].runtime, cfg.runners.linux_runtime);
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
