use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use minirunner_core::app_setup::{account, Key, Verified};
use minirunner_core::cache::{gb_to_bytes, scan_cache_dir};
use minirunner_core::config::{
    default_config_path, default_work_root, memory_budget_error, AuthMode, Config, ConfigError,
    LinuxRuntime,
};
use minirunner_core::engine::{Engine, Snapshot};
use minirunner_core::fixed;
use minirunner_core::free_pool::{MacSignal, MacState, LOCAL, VARIABLE};
use minirunner_core::github::{
    BillingUsage, GithubApi, GithubClient, GithubEndpoint, ReqwestTransport,
};
use minirunner_core::monitor::{disk_usage_gb, memory_reading, LiveProbe};
use minirunner_core::router::{PublishReason, RouterPayload, SyncRecord};
use minirunner_core::runner::{CommandSpawner, OnDemandJit};
use minirunner_core::secrets::{system_secret_store, SecretStore, ACCOUNT_PAT};
use minirunner_core::timeutil::{now_unix, year_month};

type Fleet = Engine<CommandSpawner, OnDemandJit>;

/// Fixed listeners poll their hooks every two seconds. Avoid a full Docker
/// probe on every tick, and never reuse an answer across engine changes.
#[derive(Default)]
struct DockerHealth {
    last_check: Option<(LinuxRuntime, u64, bool)>,
}

impl DockerHealth {
    async fn available(
        &mut self,
        cfg: &Config,
        now: u64,
        probe: impl FnOnce(LinuxRuntime) -> bool + Send + 'static,
    ) -> bool {
        if !cfg.runners.os_mode.uses_linux() {
            self.last_check = None;
            return true;
        }
        let runtime = cfg.runners.linux_runtime;
        if let Some((checked, at, ok)) = self.last_check {
            let ttl = if ok { 10 } else { 5 };
            if checked == runtime && now.checked_sub(at).is_some_and(|age| age < ttl) {
                return ok;
            }
        }
        let ok = tokio::task::spawn_blocking(move || probe(runtime))
            .await
            .unwrap_or(false);
        self.last_check = Some((runtime, now, ok));
        ok
    }
}

struct CachedToken {
    value: String,
    expires: u64,
    github: minirunner_core::config::GithubConfig,
    router: minirunner_core::config::RouterConfig,
}

pub struct Host {
    engine: Mutex<Fleet>,
    secrets: Mutex<Box<dyn SecretStore>>,
    token: Mutex<Option<CachedToken>>,
    config_path: PathBuf,
    quitting: AtomicBool,
}

impl Host {
    pub fn open() -> Result<Arc<Self>, String> {
        let config_path = default_config_path();
        let (config, startup_error) = load_config(&config_path);
        let secrets = system_secret_store();
        let engine = Engine::new(
            config,
            CommandSpawner::default(),
            OnDemandJit,
            default_work_root(),
        )
        .map_err(|err| err.to_string())?;
        let host = Arc::new(Self {
            engine: Mutex::new(engine),
            secrets: Mutex::new(secrets),
            token: Mutex::new(None),
            config_path,
            quitting: AtomicBool::new(false),
        });
        host.refresh_flags();
        if let Some(message) = startup_error {
            let _ = host.with_engine(|engine| engine.note_publish_failure(message));
        }
        Ok(host)
    }

    pub fn supervisor_running(&self) -> bool {
        self.with_engine(|e| e.supervisor_running())
            .unwrap_or(false)
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        self.with_engine(|engine| {
            let Some(running) = engine.daemon_snapshot() else {
                return engine.snapshot();
            };
            // After setup is saved, a previous poll may still be in flight.
            // Never offer a workflow for a repository that was just removed.
            if running.config != *engine.config()
                && running.workers.is_empty()
                && Config::load_path(&self.config_path).as_ref().ok() == Some(engine.config())
            {
                return engine.snapshot();
            }
            running
        })
    }

    pub async fn installed_repositories(&self) -> Result<Vec<String>, String> {
        let cfg = self.snapshot()?.config;
        let token = self.access_token(&cfg).await?;
        let installation = cfg
            .github
            .device_app
            .as_ref()
            .map(|_| minirunner_core::app_setup::numeric(&cfg.github.installation_id))
            .transpose()?;
        minirunner_core::manifest::accessible_repositories(&token, installation).await
    }

    pub async fn workflow_client(
        &self,
        repo: &str,
    ) -> Result<GithubClient<ReqwestTransport>, String> {
        let mut config = self.snapshot()?.config;
        if !config.onboarding_completed
            || config.github.scope != minirunner_core::config::Scope::Repo
            || !(repo == config.github.target
                || config.github.repositories.iter().any(|r| r == repo))
        {
            return Err("Choose a connected repository.".into());
        }
        let token = self.access_token(&config).await?;
        config.github.target = repo.into();
        github_client(token, &config)
    }

    pub fn cache_root(&self) -> Result<PathBuf, String> {
        self.with_engine(|engine| engine.config().cache_root())
    }

    pub fn set_secret(&self, account: &str, value: &str) -> Result<(), String> {
        self.secrets
            .lock()
            .map_err(|err| err.to_string())?
            .set(account, value)
            .map_err(|err| err.to_string())?;
        if let Ok(mut token) = self.token.lock() {
            *token = None;
        }
        self.refresh_flags();
        Ok(())
    }

    pub fn saved_key(&self, config: &Config) -> Result<Key, String> {
        if config.github.device_app.is_some() {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot check GitHub sign-in.")?
                .block_on(self.access_token(config))?;
        }
        self.read_key(config)
    }

    pub fn device_key(&self, config: &Config) -> Result<Key, String> {
        if config.github.device_app.is_none() {
            return Err("No saved App sign-in.".into());
        }
        self.read_key(config)
    }

    fn read_key(&self, config: &Config) -> Result<Key, String> {
        let store = self.secrets.lock().map_err(|_| "Keychain unavailable.")?;
        Key::saved(store.as_ref(), &config.github)
    }

    pub fn save_config(&self, config: Config) -> Result<Snapshot, String> {
        if config.github.auth_mode != AuthMode::Pat {
            return Err("Verify GitHub access before enabling runners.".into());
        }
        self.save(config, None)
    }

    pub async fn enable_fixed(
        &self,
        base: &Config,
        reviewed: &fixed::Review,
        runtime: minirunner_core::config::LinuxRuntime,
        count: u32,
        memory_gb: u32,
    ) -> Result<Snapshot, String> {
        let check = || -> Result<(), String> {
            let current = self.snapshot()?;
            if !current.workers.is_empty()
                || current.draining
                || (base.is_fixed() && self.supervisor_running() && !current.manual_pause)
                || current.config != *base
                || Config::load_path(&self.config_path).as_ref().ok() != Some(base)
            {
                return Err(
                    "Workers active or settings changed. Pause and review the repository again."
                        .into(),
                );
            }
            Ok(())
        };
        fixed::validate_count(count)?;
        check()?;
        let cap = minirunner_core::config::linux_memory_cap_gb(memory_reading().available_gb, 0.0);
        if !(1..=12).contains(&memory_gb) || memory_gb > cap {
            return Err(format!(
                "Choose 1–12 GB per runner. Currently available for runners: {cap} GB."
            ));
        }
        let registrations =
            fixed::register(&default_work_root(), base, reviewed, runtime, count).await?;
        let config =
            fixed::configuration(base, reviewed.target(), registrations, runtime, memory_gb)?;
        check()?;
        self.save(config, None)
    }

    pub fn enable_app(
        &self,
        config: Config,
        base: &Config,
        verified: &Verified,
    ) -> Result<Snapshot, String> {
        self.save(config, Some((base, verified)))
    }

    fn save(
        &self,
        mut config: Config,
        review: Option<(&Config, &Verified)>,
    ) -> Result<Snapshot, String> {
        config.validate().map_err(|err| err.to_string())?;
        self.with_engine(|engine| engine.check_transition(&config))??;
        let held_gb = self
            .with_engine(|engine| {
                engine.workers().len() as f64
                    * f64::from(engine.config().runners.container_memory_gb)
            })
            .unwrap_or(0.0);
        let reading = memory_reading();
        if let Some(message) = memory_budget_error(&config, reading.available_gb, held_gb) {
            return Err(message);
        }
        if let Some((base, verified)) = review {
            let current = self.snapshot()?;
            if !current.workers.is_empty() || current.config != *base {
                return Err("Workers active or settings changed. Drain and review again.".into());
            }
            let store = self.secrets.lock().map_err(|_| "Keychain unavailable.")?;
            verified.persist(store.as_ref(), &mut config, |cfg| {
                verified.validate_config(cfg)?;
                if !self.snapshot()?.workers.is_empty()
                    || Config::load_path(&self.config_path).as_ref().ok() != Some(base)
                {
                    return Err("Settings changed on disk. Reopen setup.".into());
                }
                cfg.save_to_path(&self.config_path)
                    .map_err(|err| err.to_string())
            })?;
        } else {
            config
                .save_to_path(&self.config_path)
                .map_err(|err| err.to_string())?;
        }
        *self.token.lock().map_err(|e| e.to_string())? = None;
        self.with_engine(|engine| {
            engine.apply_config(config).map_err(|err| err.to_string())?;
            Ok::<_, String>(engine.snapshot())
        })?
    }

    pub fn save_policy(&self, policy: minirunner_core::config::RouterConfig) -> Result<(), String> {
        let mut cfg = Config::load_path(&self.config_path).map_err(|e| e.to_string())?;
        cfg.router = policy;
        cfg.validate().map_err(|e| e.to_string())?;
        cfg.save_to_path(&self.config_path)
            .map_err(|e| e.to_string())?;
        self.with_engine(|e| e.apply_config(cfg).map_err(|e| e.to_string()))?
    }

    pub fn save_cleanup(
        &self,
        previous: &minirunner_core::config::CacheConfig,
        cleanup: minirunner_core::config::CacheConfig,
    ) -> Result<(), String> {
        let mut cfg = Config::load_path(&self.config_path).map_err(|e| e.to_string())?;
        if &cfg.cache != previous || cleanup.root_dir != cfg.cache.root_dir {
            return Err("Cache settings changed. Refresh and try again.".into());
        }
        cfg.cache = cleanup;
        cfg.save_to_path(&self.config_path)
            .map_err(|e| e.to_string())?;
        self.with_engine(|e| e.apply_config(cfg).map_err(|e| e.to_string()))?
    }

    pub async fn set_standby(&self, enable: bool) -> Result<(), String> {
        let config = Config::load_path(&self.config_path).map_err(|e| e.to_string())?;
        if !config.onboarding_completed || !hosted_pool(&config) {
            return Err("Connect an organization with the free pool first.".into());
        }
        if config.router.pool_standby == enable {
            return Ok(());
        }
        if !enable && !self.supervisor_running() {
            // With no supervisor there is nobody to retire the old heartbeat.
            // Confirm disarming on GitHub before losing the old config.
            let token = self.access_token(&config).await?;
            for repo in &config.github.repositories {
                let mut cfg = config.clone();
                cfg.github.target = repo.clone();
                let mac = MacSignal::new(&cfg, MacState::Paused, now_unix())?;
                github_client(token.clone(), &cfg)?
                    .publish_pool(LOCAL, Some(&mac))
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        if Config::load_path(&self.config_path).as_ref().ok() != Some(&config) {
            return Err("Settings changed. Check the connection again.".into());
        }
        let mut policy = config.router;
        policy.pool_standby = enable;
        self.save_policy(policy)
    }

    pub fn toggle_pause(&self) -> Result<Snapshot, String> {
        self.with_engine(|engine| {
            let snapshot = engine
                .daemon_snapshot()
                .unwrap_or_else(|| engine.snapshot());
            if snapshot.manual_pause || snapshot.draining {
                engine.resume();
            } else {
                engine.pause();
            }
            engine
                .daemon_snapshot()
                .unwrap_or_else(|| engine.snapshot())
        })
    }

    pub fn request_quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    // Only a supervisor shutdown may hand off to the Worker. A configuration
    // change, a failed scan or a manual pause disarms the old target instead.
    async fn reset_routing(&self, shutdown: bool) {
        if let Ok((config, payload)) =
            self.with_engine(|engine| (engine.config().clone(), engine.offline_payload(now_unix())))
        {
            let seconds = if hosted_pool(&config) { 15 } else { 5 };
            if tokio::time::timeout(
                Duration::from_secs(seconds),
                self.publish(&config, payload, PublishReason::Offline, shutdown),
            )
            .await
            .is_err()
            {
                let _ = self.with_engine(|e| {
                    e.note_publish_failure("Timed out resetting routing on GitHub.")
                });
                eprintln!("Timed out resetting routing. Check the last GitHub variable value.");
            }
        }
    }

    pub async fn supervise(self: Arc<Self>) {
        let _owner = match self.with_engine(|e| e.acquire()).and_then(|r| r) {
            Ok(owner) => owner,
            Err(err) => {
                eprintln!("{err}");
                let _ = self.with_engine(|e| e.note_publish_failure(err));
                return;
            }
        };
        let stop = default_work_root().join("stop-request");
        let _ = std::fs::remove_file(&stop);
        let disk_path = match self.cache_root() {
            Ok(root) => {
                let _ = std::fs::create_dir_all(&root);
                if root.exists() {
                    root
                } else {
                    PathBuf::from("/")
                }
            }
            Err(_) => return,
        };
        let mut probe = LiveProbe::new(disk_path);
        let mut last_billing = 0u64;

        let mut last_cache = 0u64;
        let mut maintenance: Option<tokio::task::JoinHandle<()>> = None;
        let mut queues = fixed::QueuePoller::default();
        let mut docker = DockerHealth::default();
        let mut fixed_access: Option<(
            minirunner_core::config::GithubConfig,
            u64,
            Result<(), String>,
        )> = None;
        loop {
            if stop.exists() {
                self.request_quit();
            }
            if self.quitting() {
                let _ = self.with_engine(|e| e.begin_shutdown());
                if self.with_engine(|e| e.workers().is_empty()).unwrap_or(true) {
                    self.reset_routing(true).await;
                    let _ = std::fs::remove_file(&stop);
                    break;
                }
            }
            let loaded = Config::load_path(&self.config_path).map_err(|e| e.to_string());
            // Use the old target set and credentials before switching Apps or
            // disconnecting a repository. A GitHub variable has no expiry.
            if let Ok(new) = &loaded {
                if self
                    .with_engine(|e| retire_pool(e.config(), new))
                    .unwrap_or(false)
                {
                    self.reset_routing(false).await;
                }
            }
            match loaded
                .and_then(|config| self.with_engine(|engine| engine.reload_controls(config))?)
            {
                Ok(true) => {
                    if let Ok(mut cache) = self.token.lock() {
                        *cache = None;
                    }

                    last_billing = 0;
                    last_cache = 0;
                }
                Err(err) => {
                    let _ = self.with_engine(|engine| {
                        engine.pause();
                        engine.note_publish_failure(err);
                    });
                }
                _ => {}
            }
            let now = now_unix();
            if !self.quitting()
                && now
                    .checked_sub(last_cache)
                    .is_none_or(|elapsed| elapsed >= 60)
                && maintenance.as_ref().is_none_or(|task| task.is_finished())
            {
                let host = self.clone();
                maintenance = Some(tokio::task::spawn_blocking(move || {
                    if let Err(err) = host.refresh_cache() {
                        eprintln!("MiniRunner cleanup: {err}");
                    }
                }));
                last_cache = now;
            }
            if !self
                .with_engine(|e| e.config().onboarding_completed || !e.workers().is_empty())
                .unwrap_or(false)
            {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let interval = self
                .with_engine(|engine| {
                    let cfg = engine.config();
                    let interval = cfg.scaling.poll_interval_sec.max(1);
                    if hosted_pool(cfg) {
                        // A scan visits one repository. Aim to refresh all queues
                        // in 45s with room for network overhead. Bound API traffic.
                        interval
                            .min((45 / cfg.github.repositories.len().max(1) as u64).clamp(3, 30))
                    } else if cfg.router.github_auto || cfg.router.free_pool.is_some() {
                        interval.min(30)
                    } else {
                        interval
                    }
                })
                .unwrap_or(10);
            let sample = probe.sample(now);
            self.refresh_flags();
            if self
                .with_engine(|e| {
                    e.config().router.enabled
                        && (e.config().github.auth_mode != AuthMode::GithubApp
                            || e.config().github.app_billing)
                })
                .unwrap_or(false)
                && now.saturating_sub(last_billing) >= 120
            {
                self.refresh_billing().await;
                last_billing = now;
            }
            let Ok(config) = self.with_engine(|e| e.config().clone()) else {
                break;
            };
            let available = docker
                .available(&config, now, crate::env::engine_reachable)
                .await;
            if !self
                .with_engine(|e| {
                    if e.config() != &config {
                        return false;
                    }
                    e.set_docker_available(available);
                    true
                })
                .unwrap_or(false)
            {
                continue;
            }
            if config.is_fixed() {
                let pausing =
                    self.quitting() || self.with_engine(|e| e.manually_paused()).unwrap_or(true);
                let mut access = if pausing {
                    fixed_access = None;
                    Ok(())
                } else if let Some((_, _, result)) =
                    fixed_access.as_ref().filter(|(github, at, _)| {
                        github == &config.github && now.checked_sub(*at).is_some_and(|age| age < 60)
                    })
                {
                    result.clone()
                } else {
                    let result = fixed::verify_access(&config).await;
                    fixed_access = Some((config.github.clone(), now, result.clone()));
                    result
                };
                let reading = if access.is_ok() && !pausing {
                    queues.poll(&config, now)
                } else {
                    queues = Default::default();
                    None
                };
                let _ = self.with_engine(|e| {
                    if e.config() != &config {
                        return;
                    }
                    if let Some((repo, sample, at)) = reading {
                        e.observe_fixed_queue(repo, sample, at);
                    }
                    if default_work_root().join("paused").exists() || self.quitting() {
                        access = Ok(());
                        if self.quitting() {
                            e.begin_shutdown();
                        } else {
                            e.pause();
                        }
                    }
                    if let Err(err) = e.fixed_cycle(sample, access) {
                        e.note_publish_failure(err);
                    }
                    if let Err(err) = e.publish_snapshot() {
                        eprintln!("snapshot: {err}");
                    }
                });
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            fixed_access = None;
            queues = Default::default();
            let client = self
                .access_token(&config)
                .await
                .and_then(|t| github_client(t, &config));
            if config.router.free_pool.is_some_and(|p| p.hosted())
                && now.saturating_sub(last_billing) >= 60
                && !self.quitting()
                && self.with_engine(|e| !e.manually_paused()).unwrap_or(false)
            {
                let (checks, billing) =
                    crate::free_pool::inspect(&config, client.as_ref().ok(), now).await;
                let _ = self.with_engine(|engine| {
                    if engine.config() == &config {
                        engine.set_pool_checks(checks);
                        engine.set_billing(billing);
                    }
                });
                last_billing = now;
            }
            let publish_plan =
                minirunner_core::engine::lifecycle::cycle(&self.engine, &config, client, sample)
                    .await;
            if let Err(err) = &publish_plan {
                if hosted_pool(&config) {
                    self.reset_routing(false).await;
                }
                let _ = self.with_engine(|e| e.note_publish_failure(err.clone()));
            }
            if let Ok(Some((payload, reason))) = publish_plan {
                self.publish(&config, payload, reason, false).await;
            }
            if let Err(err) = self
                .with_engine(|e| e.publish_snapshot().map_err(|err| err.to_string()))
                .and_then(|r| r)
            {
                eprintln!("snapshot: {err}");
            }
            if self.quitting() {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let paused = self.with_engine(|e| e.manually_paused()).unwrap_or(false);
            let pause_marker = default_work_root().join("paused");
            for _ in 0..interval {
                if self.quitting() || stop.exists() || pause_marker.exists() != paused {
                    break;
                }
                let _ = self.with_engine(|engine| {
                    if let Err(e) = engine.route_waiting(now_unix()) {
                        engine.note_publish_failure(e);
                    }
                });
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }

    fn can_publish_hosted(&self, config: &Config, label: &str) -> bool {
        let root = default_work_root();
        !self.quitting()
            && !root.join("paused").exists()
            && !root.join("stop-request").exists()
            && Config::load_path(&self.config_path).as_ref().ok() == Some(config)
            && self
                .with_engine(|e| e.config() == config && e.pool_label_is_current(label, now_unix()))
                .unwrap_or(false)
    }

    async fn publish(
        &self,
        config: &Config,
        mut payload: RouterPayload,
        reason: PublishReason,
        shutdown: bool,
    ) {
        let mut engine_down = false;
        let free_pool = hosted_pool(config);
        let (variable, mut json) = if free_pool {
            if payload.offline
                || (payload.overflow_label != LOCAL
                    && !self.can_publish_hosted(config, &payload.overflow_label))
            {
                payload.overflow_label = LOCAL.into();
            }
            (VARIABLE, payload.overflow_label.clone())
        } else if config.router.github_auto {
            if payload.free_slots > 0 && config.runners.os_mode.uses_linux() {
                let runtime = config.runners.linux_runtime;
                if !tokio::task::spawn_blocking(move || crate::env::engine_reachable(runtime))
                    .await
                    .unwrap_or(false)
                {
                    payload.free_slots = 0;
                    engine_down = true;
                }
            }
            (
                minirunner_core::router::AUTO_VARIABLE,
                payload.availability_json(),
            )
        } else if config.router.enabled && config.router.publish_state {
            (config.router.state_variable.as_str(), payload.to_json())
        } else {
            return;
        };
        let detail = match self.access_token(config).await {
            Ok(token) => {
                let targets = if config.github.repositories.is_empty() {
                    vec![config.github.target.clone()]
                } else {
                    config.github.repositories.clone()
                };
                let mut failures = vec![];
                let mut remaining = targets.iter();
                loop {
                    if free_pool && json != LOCAL && !self.can_publish_hosted(config, &json) {
                        // A pause or stale sample during the batch must restore
                        // even the repositories already updated in this pass.
                        json = LOCAL.into();
                        payload.overflow_label = json.clone();
                        remaining = targets.iter();
                        failures.clear();
                        continue;
                    }
                    let Some(target) = remaining.next() else {
                        break;
                    };
                    let mut cfg = config.clone();
                    cfg.github.target = target.clone();
                    let result = match github_client(token.clone(), &cfg) {
                        Ok(client) if free_pool && config.router.pool_standby => {
                            let paused = default_work_root().join("paused").exists()
                                || self.with_engine(|e| e.manually_paused()).unwrap_or(true)
                                || Config::load_path(&self.config_path).as_ref().ok()
                                    != Some(config);
                            let state = mac_state(paused, payload.offline, shutdown);
                            match MacSignal::new(&cfg, state, now_unix()) {
                                Ok(signal) => client
                                    .publish_pool(&json, Some(&signal))
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(e) => Err(e),
                            }
                        }
                        Ok(client) if free_pool => client
                            .publish_runner(&json)
                            .await
                            .map_err(|e| e.to_string()),
                        Ok(client) if config.router.github_auto => client
                            .publish_capacity(&json)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                        Ok(client) => client
                            .upsert_variable(variable, &json)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string()),
                        Err(e) => Err(e),
                    };
                    if let Err(e) = result {
                        failures.push(format!("{target}: {e}"))
                    }
                }
                if failures.is_empty() {
                    Ok("Updated".to_string())
                } else {
                    Err(failures.join("; "))
                }
            }
            Err(err) => Err(err),
        };
        if reason == PublishReason::Offline {
            if let Err(err) = &detail {
                eprintln!("Could not reset routing on GitHub: {err}");
            }
        }
        let _ = self.with_engine(|engine| match &detail {
            Ok(detail) => {
                engine.note_publish_success(payload.clone(), payload.updated_at);
                if engine_down && engine.config() == config {
                    engine.set_docker_available(false);
                }
                engine.record_sync(SyncRecord {
                    at_unix: payload.updated_at,
                    reason: reason.as_str().into(),
                    ok: true,
                    detail: detail.clone(),
                    free_slots: payload.free_slots,
                    overflow_label: payload.overflow_label.clone(),
                    payload_json: json.clone(),
                });
            }
            Err(err) => {
                engine.note_publish_failure(err.clone());
                engine.record_sync(SyncRecord {
                    at_unix: payload.updated_at,
                    reason: reason.as_str().into(),
                    ok: false,
                    detail: err.clone(),
                    free_slots: payload.free_slots,
                    overflow_label: payload.overflow_label.clone(),
                    payload_json: json.clone(),
                });
            }
        });
    }

    async fn access_token(&self, config: &Config) -> Result<String, String> {
        let now = now_unix();
        if let Ok(cache) = self.token.lock() {
            if let Some(cached) = cache.as_ref() {
                if cached.github == config.github
                    && cached.router == config.router
                    && cached.expires
                        > now.saturating_add(if config.github.device_app.is_some() {
                            300
                        } else {
                            60
                        })
                {
                    return Ok(cached.value.clone());
                }
            }
        }
        if config.github.auth_mode == AuthMode::GithubApp && config.github.device_app.is_some() {
            let _lock = device_lock(&default_work_root()).await?;
            let key = self.read_key(config)?;
            let (token, expires) =
                minirunner_core::app_setup::device::active(&config.github, key, |old, new| {
                    let slot = account(&config.github);
                    let store = self.secrets.lock().map_err(|_| "Keychain unavailable.")?;
                    if store.get(&slot).ok().flatten().as_deref() != Some(old) {
                        return Err("GitHub sign-in changed. Sign in again.".into());
                    }
                    store.set(&slot, new).map_err(|_| {
                        "Cannot save refreshed GitHub sign-in. Sign in again.".to_owned()
                    })
                })
                .await?;
            self.store_token(config, token.clone(), expires);
            return Ok(token);
        }
        let token = match config.github.auth_mode {
            AuthMode::Fixed => return Err("Fixed runners use GitHub CLI access.".into()),
            AuthMode::Pat => self
                .secrets
                .lock()
                .map_err(|err| err.to_string())?
                .get(ACCOUNT_PAT)
                .map_err(|err| err.to_string())?
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| "GitHub PAT is not in the Keychain".to_string())?,
            AuthMode::GithubApp => {
                if config.github.app_id.trim().is_empty()
                    || config.github.installation_id.trim().is_empty()
                {
                    return Err("GitHub App id and installation id are required".into());
                }
                let key = self.read_key(config)?;
                let (token, expires) = key.installation_token(config, now).await?;
                self.store_token(config, token.clone(), expires);
                return Ok(token);
            }
        };
        self.store_token(config, token.clone(), now.saturating_add(50 * 60));
        Ok(token)
    }

    async fn refresh_billing(&self) {
        let Ok(config) = self.with_engine(|engine| engine.config().clone()) else {
            return;
        };
        let (year, month) = year_month(now_unix());
        let client = self
            .access_token(&config)
            .await
            .and_then(|token| github_client(token, &config));
        let usage = match client {
            Ok(client) => client
                .billing_usage(year, month)
                .await
                .unwrap_or_else(|err| BillingUsage::Unavailable {
                    reason: err.to_string(),
                }),
            Err(reason) => BillingUsage::Unavailable { reason },
        };
        let _ = self.with_engine(|engine| {
            if engine.config().github == config.github && year_month(now_unix()) == (year, month) {
                engine.set_billing(usage)
            }
        });
    }

    fn refresh_cache(&self) -> Result<(), String> {
        let (config, prefixes) =
            self.with_engine(|engine| (engine.config().clone(), engine.active_cache_paths()))?;
        let root = config.cache_root();
        if config.onboarding_completed {
            let records = scan_cache_dir(&root, &prefixes).map_err(|e| e.to_string())?;
            // A scan can overlap a policy edit or a new worker. Reload the
            // policy and take the active cache locks again before removal.
            let current = Config::load_path(&self.config_path).map_err(|e| e.to_string())?;
            if config.cache != current.cache || self.quitting() {
                return Ok(());
            }
            let (before, _) = disk_usage_gb(&root).ok_or("Cannot measure cache volume")?;
            let count = self.with_engine(|engine| {
                if engine.config().cache != config.cache || self.quitting() {
                    return Ok(0);
                }
                engine.replace_cache_records(records);
                engine
                    .lru_cleanup(before, now_unix())
                    .map(|plan| plan.delete.len())
                    .map_err(|e| e.to_string())
            })??;
            if count > 0 {
                let (after, _) = disk_usage_gb(&root).ok_or("Cannot measure cache volume")?;
                crate::cleanup::record(count, gb_to_bytes(before), gb_to_bytes(after))
                    .map_err(|e| e.to_string())?;
            }
        }
        crate::cleanup::run(&config.cache, true, || {
            use minirunner_core::runner::WorkerState;
            self.with_engine(|engine| {
                !self.quitting()
                    && engine.config().cache == config.cache
                    && engine
                        .workers()
                        .iter()
                        .all(|w| matches!(w.state, WorkerState::Idle | WorkerState::Exited))
            })
            .map_err(std::io::Error::other)
        })
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn refresh_flags(&self) {
        if self
            .with_engine(|e| e.config().is_fixed() || !e.config().onboarding_completed)
            .unwrap_or(true)
        {
            let _ = self.with_engine(|engine| engine.set_credential_flags(false, false));
            return;
        }
        let pat = self.secret_present(ACCOUNT_PAT);
        let app_key = self
            .with_engine(|e| account(&e.config().github))
            .is_ok_and(|slot| self.secret_present(&slot));
        let _ = self.with_engine(|engine| engine.set_credential_flags(pat, app_key));
    }

    fn secret_present(&self, account: &str) -> bool {
        self.secrets
            .lock()
            .ok()
            .and_then(|store| store.get(account).ok())
            .flatten()
            .filter(|value| !value.trim().is_empty())
            .is_some()
    }

    fn store_token(&self, config: &Config, value: String, expires: u64) {
        if let Ok(mut token) = self.token.lock() {
            *token = Some(CachedToken {
                value,
                expires,
                github: config.github.clone(),
                router: config.router.clone(),
            });
        }
    }

    fn with_engine<T>(&self, body: impl FnOnce(&mut Fleet) -> T) -> Result<T, String> {
        let mut engine = self.engine.lock().map_err(|err| err.to_string())?;
        Ok(body(&mut engine))
    }
}

// The CLI and the app can both request access while a supervisor runs.
// GitHub invalidates the previous refresh token as soon as it is used.
async fn device_lock(root: &std::path::Path) -> Result<std::fs::File, String> {
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".device-refresh.lock"))
        .map_err(|_| "Cannot lock GitHub sign-in.")?;
    let until = std::time::Instant::now() + Duration::from_secs(18);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            _ => return Err("GitHub sign-in is busy. Try again.".into()),
        }
    }
}

fn mac_state(paused: bool, offline: bool, shutdown: bool) -> MacState {
    if paused || (offline && !shutdown) {
        MacState::Paused
    } else if offline {
        MacState::Offline
    } else {
        MacState::Online
    }
}

fn hosted_pool(config: &Config) -> bool {
    config
        .router
        .free_pool
        .is_some_and(|policy| policy.hosted())
}

fn retire_pool(old: &Config, new: &Config) -> bool {
    hosted_pool(old)
        && old.onboarding_completed
        && (!new.onboarding_completed
            || (old.router.pool_standby && !new.router.pool_standby)
            || old.github != new.github
            || old.router.free_pool != new.router.free_pool)
}

fn load_config(path: &std::path::Path) -> (Config, Option<String>) {
    match Config::load_path(path) {
        Ok(config) => (config, None),
        Err(ConfigError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            match Config::load_or_default(path) {
                Ok(config) => (config, None),
                Err(err) => (Config::default(), Some(err.to_string())),
            }
        }
        Err(err) => (Config::default(), Some(err.to_string())),
    }
}

fn github_client(token: String, config: &Config) -> Result<GithubClient<ReqwestTransport>, String> {
    let transport = ReqwestTransport::new(token).map_err(|err| err.to_string())?;
    Ok(GithubClient::new(
        transport,
        GithubEndpoint::new(config.github.scope, config.github.target.clone()),
        config.github.included_minutes as f64,
    )
    .with_gh_plan_check(config.github.verify_free_plan_with_gh))
}

#[cfg(test)]
mod tests {
    use super::*;
    use minirunner_core::config::FreePool;

    #[tokio::test]
    async fn retry_the_selected_engine_without_falling_back_or_probing_native_jobs() {
        use minirunner_core::config::OsMode;
        let mut health = DockerHealth::default();
        let mut cfg = Config::default();
        cfg.runners.linux_runtime = LinuxRuntime::OrbStack;
        assert!(
            !health
                .available(&cfg, 10, |r| {
                    assert_eq!(r, LinuxRuntime::OrbStack);
                    false
                })
                .await
        );
        assert!(
            !health
                .available(&cfg, 12, |_| panic!("repeated too soon"))
                .await
        );
        assert!(
            health
                .available(&cfg, 15, |r| r == LinuxRuntime::OrbStack)
                .await
        );
        assert!(
            health
                .available(&cfg, 19, |_| panic!("should be cached"))
                .await
        );
        cfg.runners.linux_runtime = LinuxRuntime::Docker;
        assert!(
            !health
                .available(&cfg, 20, |r| {
                    assert_eq!(r, LinuxRuntime::Docker);
                    false
                })
                .await
        );
        assert!(health.available(&cfg, 18, |_| true).await);
        cfg.runners.os_mode = OsMode::Macos;
        assert!(
            health
                .available(&cfg, 40, |_| panic!("native jobs do not need Docker"))
                .await
        );
        assert!(health.last_check.is_none());
    }

    #[tokio::test]
    async fn refresh_lock_is_exclusive_and_released_after_use() {
        let dir = std::env::temp_dir().join(minirunner_core::manifest::generate_state().unwrap());
        std::fs::create_dir(&dir).unwrap();
        let lock = device_lock(&dir).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), device_lock(&dir))
                .await
                .is_err()
        );
        drop(lock);
        drop(device_lock(&dir).await.unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_shutdown_without_a_pause_can_handoff() {
        assert_eq!(mac_state(false, false, false), MacState::Online);
        assert_eq!(mac_state(true, false, false), MacState::Paused);
        assert_eq!(mac_state(false, true, false), MacState::Paused);
        assert_eq!(mac_state(true, true, true), MacState::Paused);
        assert_eq!(mac_state(false, true, true), MacState::Offline);
    }

    #[test]
    fn reset_the_previous_pool_when_targets_or_access_change() {
        let mut current = Config::default();
        current.github.repositories = vec!["acme/web".into(), "acme/api".into()];
        current.router.free_pool = Some(FreePool::for_owner(true));
        current.onboarding_completed = true;
        let mut next = current.clone();
        next.runners.max_concurrent += 1;
        assert!(!retire_pool(&current, &next));
        next.github.repositories.pop();
        assert!(retire_pool(&current, &next));
        let mut next = current.clone();
        next.router.free_pool = None;
        assert!(retire_pool(&current, &next));
        assert!(!retire_pool(&next, &current));
        let mut next = current.clone();
        next.onboarding_completed = false;
        assert!(retire_pool(&current, &next));
        let mut next = current.clone();
        next.router.pool_standby = true;
        assert!(!retire_pool(&current, &next));
        assert!(retire_pool(&next, &current));
    }
}
