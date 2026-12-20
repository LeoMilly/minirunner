use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use minirunner_core::app_setup::{account, Key, Verified};
use minirunner_core::cache::scan_cache_dir;
use minirunner_core::config::{
    default_config_path, default_work_root, memory_budget_error, AuthMode, Config, ConfigError,
};
use minirunner_core::engine::{Engine, Snapshot};
use minirunner_core::github::{
    exchange_installation_token, mint_app_jwt, BillingUsage, GithubApi, GithubClient,
    GithubEndpoint, ReqwestTransport,
};
use minirunner_core::monitor::{disk_usage_gb, memory_reading, LiveProbe};
use minirunner_core::router::{PublishReason, RouterPayload, SyncRecord};
use minirunner_core::runner::{CommandSpawner, OnDemandJit};
use minirunner_core::secrets::{system_secret_store, SecretStore, ACCOUNT_PAT};
use minirunner_core::timeutil::{now_unix, year_month};

type Fleet = Engine<CommandSpawner, OnDemandJit>;

struct CachedToken {
    value: String,
    expires: u64,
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

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        self.with_engine(|engine| {
            engine
                .daemon_snapshot()
                .unwrap_or_else(|| engine.snapshot())
        })
    }

    pub async fn installed_repositories(&self) -> Result<Vec<String>, String> {
        let cfg = self.snapshot()?.config;
        let token = self.access_token(&cfg).await?;
        minirunner_core::manifest::private_repositories(&token).await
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
        let store = self.secrets.lock().map_err(|_| "Keychain unavailable.")?;
        Key::saved(store.as_ref(), &config.github)
    }

    pub fn save_config(&self, config: Config) -> Result<Snapshot, String> {
        if config.github.auth_mode == AuthMode::GithubApp {
            return Err("Verify GitHub App access before enabling runners.".into());
        }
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
            engine.snapshot()
        })
    }

    pub fn request_quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub async fn publish_offline(&self) {
        let payload = self
            .with_engine(|engine| engine.offline_payload(now_unix()))
            .ok();
        if let Some(payload) = payload {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                self.publish(payload, PublishReason::Offline),
            )
            .await;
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
        loop {
            if stop.exists() {
                self.request_quit();
            }
            if self.quitting() {
                let _ = self.with_engine(|e| e.begin_shutdown());
                if self.with_engine(|e| e.workers().is_empty()).unwrap_or(true) {
                    self.publish_offline().await;
                    let _ = std::fs::remove_file(&stop);
                    break;
                }
            }
            match Config::load_path(&self.config_path)
                .map_err(|e| e.to_string())
                .and_then(|config| self.with_engine(|engine| engine.reload_controls(config))?)
            {
                Ok(true) => {
                    if let Ok(mut cache) = self.token.lock() {
                        *cache = None;
                    }

                    last_billing = 0;
                }
                Err(err) => {
                    let _ = self.with_engine(|engine| {
                        engine.pause();
                        engine.note_publish_failure(err);
                    });
                }
                _ => {}
            }
            if !self
                .with_engine(|e| e.config().onboarding_completed || !e.workers().is_empty())
                .unwrap_or(false)
            {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let interval = self
                .with_engine(|engine| engine.config().scaling.poll_interval_sec.max(1))
                .unwrap_or(10);
            let now = now_unix();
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
            if now.saturating_sub(last_cache) >= 60 {
                self.refresh_cache(sample.disk_free_gb).await;
                last_cache = now;
            }
            let Ok(config) = self.with_engine(|e| e.config().clone()) else {
                break;
            };
            let client = self
                .access_token(&config)
                .await
                .and_then(|t| github_client(t, &config));
            let publish_plan =
                minirunner_core::engine::lifecycle::cycle(&self.engine, &config, client, sample)
                    .await;
            if let Err(err) = &publish_plan {
                let _ = self.with_engine(|e| e.note_publish_failure(err.clone()));
            }
            if let Ok(Some((payload, reason))) = publish_plan {
                self.publish(payload, reason).await;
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
            for _ in 0..interval {
                if self.quitting() || stop.exists() {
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

    async fn publish(&self, payload: RouterPayload, reason: PublishReason) {
        let Ok(config) = self.with_engine(|engine| engine.config().clone()) else {
            return;
        };
        if !config.router.enabled || !config.router.publish_state {
            return;
        }
        let variable = config.router.state_variable.clone();
        let json = payload.to_json();
        let detail = match self.access_token(&config).await {
            Ok(token) => {
                let targets = if config.github.repositories.is_empty() {
                    vec![config.github.target.clone()]
                } else {
                    config.github.repositories.clone()
                };
                let mut failures = vec![];
                for target in targets {
                    let mut cfg = config.clone();
                    cfg.github.target = target.clone();
                    let result = match github_client(token.clone(), &cfg) {
                        Ok(client) => client
                            .upsert_variable(&variable, &json)
                            .await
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
        let _ = self.with_engine(|engine| match &detail {
            Ok(detail) => {
                engine.note_publish_success(payload.clone(), payload.updated_at);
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
                if cached.expires > now.saturating_add(60) {
                    return Ok(cached.value.clone());
                }
            }
        }
        let token = match config.github.auth_mode {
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
                let key = self
                    .secrets
                    .lock()
                    .map_err(|err| err.to_string())?
                    .get(&account(&config.github))
                    .map_err(|err| err.to_string())?
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| "GitHub App private key is not in the Keychain".to_string())?;
                let jwt = mint_app_jwt(&config.github.app_id, &key, now)
                    .map_err(|err| err.to_string())?;
                let transport = ReqwestTransport::new("app-jwt").map_err(|err| err.to_string())?;
                let (token, expires) =
                    exchange_installation_token(&transport, &config.github.installation_id, &jwt)
                        .await
                        .map_err(|err| err.to_string())?;
                self.store_token(token.clone(), expires);
                return Ok(token);
            }
        };
        self.store_token(token.clone(), now.saturating_add(50 * 60));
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

    async fn refresh_cache(&self, disk_free_gb: f64) {
        let Ok((root, prefixes)) = self.with_engine(|engine| {
            let root = engine.config().cache_root();
            let prefixes = engine.active_cache_paths();
            (root, prefixes)
        }) else {
            return;
        };
        let _ = std::fs::create_dir_all(&root);
        let Ok(records) = scan_cache_dir(&root, &prefixes) else {
            return;
        };
        let disk = if disk_free_gb > 0.0 {
            disk_free_gb
        } else {
            disk_usage_gb(&root).map(|(free, _)| free).unwrap_or(1024.0)
        };
        let _ = self.with_engine(|engine| {
            engine.replace_cache_records(records);
            if let Err(err) = engine.lru_cleanup(disk, now_unix()) {
                engine.note_publish_failure(err.to_string());
            }
        });
    }

    fn refresh_flags(&self) {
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

    fn store_token(&self, value: String, expires: u64) {
        if let Ok(mut token) = self.token.lock() {
            *token = Some(CachedToken { value, expires });
        }
    }

    fn with_engine<T>(&self, body: impl FnOnce(&mut Fleet) -> T) -> Result<T, String> {
        let mut engine = self.engine.lock().map_err(|err| err.to_string())?;
        Ok(body(&mut engine))
    }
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
    ))
}
