//! Orchestrates sampling, fleet size, cache cleanup, and router payloads.
//! Publishing itself stays outside this type so unit tests can assert the payload
//! without opening a socket.

pub mod lifecycle;
pub mod pool;
mod priority;
pub use priority::Reservations;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;

use crate::cache::{
    apply_deletions, gb_to_bytes, plan_eviction, CacheError, CacheRecord, EvictConfig, EvictPlan,
};
use crate::config::{linux_memory_cap_gb, Config, ConfigError, Provider, ProviderKind};
use crate::github::{BillingUsage, HostedJobs};
use crate::monitor::{HysteresisController, PauseReason, Sample, ScaleDirective};
use crate::router::Capacity;
use crate::router::{select_overflow, PublishPlanner, PublishReason, RouterPayload, SyncRecord};
use crate::runner::{
    assert_safe_work_dir, plan_fleet, runner_labels, FleetGoal, JitSource, LaunchPlan, LinuxLaunch,
    MacosLaunch, RunnerError, Spawner, StopMode, Worker, WorkerOs, WorkerState,
    DEFAULT_RUNNER_IMAGE,
};
use crate::timeutil::{format_ymd, unix_to_ymd};

#[derive(Debug, Error)]
pub enum CoreError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Runner(#[from] RunnerError),
    #[error(transparent)]
    Cache(#[from] CacheError),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct JobDistribution {
    pub local: u32,
    pub github_free: u32,
    pub external: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobBucket {
    Local,
    GithubFree,
    External,
    Unknown,
}

pub fn classify_label(label: &str, providers: &[Provider]) -> JobBucket {
    if let Some(provider) = providers.iter().find(|provider| provider.label == label) {
        return match provider.kind {
            ProviderKind::Local => JobBucket::Local,
            ProviderKind::GithubFree => JobBucket::GithubFree,
        };
    }
    let lower = label.to_ascii_lowercase();
    if lower.starts_with("ubuntu") || lower.starts_with("windows") || lower.starts_with("macos") {
        JobBucket::GithubFree
    } else if label.is_empty() {
        JobBucket::Unknown
    } else {
        JobBucket::External
    }
}

#[derive(Debug, Clone)]
pub enum JobEvent {
    Start { worker_id: String, job_name: String },
    Finish { worker_id: String },
}

#[derive(Debug, Clone)]
pub struct TickInput {
    pub now: u64,
    pub sample: Sample,
    pub events: Vec<JobEvent>,
}

#[derive(Debug, Clone)]
pub struct TickOutcome {
    pub directive: ScaleDirective,
    pub free_slots: u32,
    pub publish: Option<(RouterPayload, PublishReason)>,
    pub spawned: Vec<String>,
    pub requested: Vec<WorkerOs>,
    pub stopped: Vec<String>,
    pub wiped: Vec<PathBuf>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct HistoryPoint {
    pub at_unix: u64,
    pub cpu_percent: f32,
    pub mem_used_percent: f32,
    pub disk_free_gb: f64,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct WorkerView {
    #[serde(default)]
    pub repository: String,
    pub id: String,
    pub os: String,
    pub status: String,
    pub job_name: Option<String>,
    pub elapsed_sec: u64,
    pub memory_used_mb: u64,
    pub memory_limit_mb: u64,
    pub started_unix: u64,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct CacheEntryView {
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub last_access_unix: u64,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct CacheGroupView {
    pub kind: String,
    pub bytes: u64,
    pub entries: u32,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct CacheView {
    pub total_bytes: u64,
    pub max_bytes: u64,
    pub last_cleanup_unix: Option<u64>,
    pub groups: Vec<CacheGroupView>,
    pub entries: Vec<CacheEntryView>,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct CredentialStatus {
    pub auth_mode: String,
    pub pat_configured: bool,
    pub app_key_configured: bool,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_pool: Option<crate::free_pool::Decision>,
    #[serde(default)]
    pub queue_sampled_at: Option<u64>,
    #[serde(default)]
    pub local_queued: Option<usize>,
    #[serde(default)]
    pub hosted_jobs: Option<HostedJobs>,
    #[serde(default)]
    pub reservations: Option<Reservations>,
    #[serde(default)]
    pub repositories: Vec<pool::RepoView>,
    pub cpu_percent: f32,
    pub mem_used_percent: f32,
    pub mem_pressure: String,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub user_active: bool,
    pub history: Vec<HistoryPoint>,
    pub workers: Vec<WorkerView>,
    pub active_slots: u32,
    pub idle_slots: u32,
    pub max_concurrent: u32,
    pub concurrency_cap: u32,
    pub free_slots: u32,
    pub paused: bool,
    #[serde(default)]
    pub docker_unavailable: bool,
    pub manual_pause: bool,
    pub draining: bool,
    pub pause_reason: Option<String>,
    pub distribution: JobDistribution,
    pub cache: CacheView,
    pub billing_percent: Option<f64>,
    pub billing_net_amount: Option<f64>,
    pub billing_used_minutes: Option<f64>,
    pub billing_included_minutes: Option<f64>,
    pub billing_note: Option<String>,
    pub overflow_label: String,
    pub mac_label: String,
    pub state_json: String,
    pub sync_history: Vec<SyncRecord>,
    pub route_yaml: String,
    pub config: Config,
    pub last_error: Option<String>,
    pub credentials: CredentialStatus,
    pub now_unix: u64,
}

pub struct Engine<S, J> {
    config: Config,
    spawner: S,
    jit: J,
    scaler: HysteresisController,
    planner: PublishPlanner,
    pool_checks: crate::free_pool::Checks,
    workers: Vec<Worker>,
    samples: VecDeque<Sample>,
    cache_entries: Vec<CacheRecord>,
    last_cache_cleanup_unix: Option<u64>,
    sync_history: Vec<SyncRecord>,
    distribution: JobDistribution,
    distribution_day: String,
    seen_remote: HashSet<String>,
    manual_pause: bool,
    docker_unavailable: bool,
    draining: bool,
    billing: BillingUsage,
    pool: pool::Pool,
    billing_at: u64,
    last_error: Option<String>,
    id_counter: u64,
    fixed_retry_at: u64,
    work_root: PathBuf,
    runner_script: PathBuf,
    runner_image: String,
    force_sync: bool,
    last_directive: ScaleDirective,
    last_payload: RouterPayload,
    pat_configured: bool,
    app_key_configured: bool,
    now_hint: u64,
}

impl<S, J> Engine<S, J>
where
    S: Spawner,
    J: JitSource,
{
    pub fn new(config: Config, spawner: S, jit: J, work_root: PathBuf) -> Result<Self, CoreError> {
        config.validate()?;
        std::fs::create_dir_all(&work_root).map_err(RunnerError::from)?;
        let work_root = work_root.canonicalize().unwrap_or(work_root);
        let scaler = HysteresisController::from_config(&config);
        let planner = PublishPlanner::for_router(&config.router);
        let payload = RouterPayload {
            capacity: Capacity::default(),
            offline: false,
            org_variable: config.github.scope == crate::config::Scope::Org,
            offline_timeout_sec: config.router.offline_timeout_sec,
            blacksmith_budget_usd: 0,
            github_enabled: false,
            billing_at: 0,
            github_jobs: 0,
            free_slots: 0,
            mac_label: config.local_label(),
            overflow_label: if config.is_fixed() {
                config.local_label()
            } else {
                select_overflow(&config.providers, &BillingUsage::default()).label
            },
            updated_at: 0,
        };
        let directive = ScaleDirective::Allow {
            max_concurrent: config.runners.max_concurrent,
        };
        Ok(Self {
            scaler,
            planner,
            pool_checks: Default::default(),
            last_directive: directive,
            last_payload: payload,
            config,
            spawner,
            jit,
            workers: Vec::new(),
            samples: VecDeque::new(),
            cache_entries: Vec::new(),
            last_cache_cleanup_unix: None,
            sync_history: Vec::new(),
            distribution: JobDistribution::default(),
            distribution_day: String::new(),
            seen_remote: HashSet::new(),
            manual_pause: false,
            docker_unavailable: false,
            draining: false,
            pool: Default::default(),
            billing: BillingUsage::default(),
            billing_at: 0,
            last_error: None,
            id_counter: 0,
            fixed_retry_at: 0,
            work_root,
            runner_script: default_runner_script(),
            runner_image: DEFAULT_RUNNER_IMAGE.into(),
            force_sync: false,
            pat_configured: false,
            app_key_configured: false,
            now_hint: 0,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn manually_paused(&self) -> bool {
        self.manual_pause
    }

    pub fn workers(&self) -> &[Worker] {
        &self.workers
    }

    fn memory_slots(&self, sample: &Sample) -> u32 {
        // Credit only measured usage, never the full limit of an idle container.
        let held_gb = self
            .workers
            .iter()
            .map(|w| w.memory_used_mb.min(w.memory_limit_mb) as f64 / 1024.0)
            .sum();
        let cap = linux_memory_cap_gb(sample.available_memory_gb, held_gb);
        let per = self.config.runners.container_memory_gb.max(1);
        cap / per
    }

    pub fn spawner(&self) -> &S {
        &self.spawner
    }

    pub fn set_runner_script(&mut self, path: PathBuf) {
        self.runner_script = path;
    }

    pub fn set_billing(&mut self, billing: BillingUsage) {
        self.billing_at = crate::timeutil::now_unix();
        self.billing = billing;
    }

    // Keep 100 one-minute slim routes plus the current (possibly unreported)
    // route. Match the offline calculation in route.yml. Units are mills.
    // Standard Linux builds have a 30-minute timeout plus rounding margin.
    fn github_jobs(&self, now: u64) -> u32 {
        self.verified_github_jobs(now).unwrap_or(0)
    }

    // A verified empty balance may allow opted-in overflow. A failed lookup
    // must not silently turn a free build into a paid one.
    fn verified_github_jobs(&self, now: u64) -> Option<u32> {
        let BillingUsage::Available {
            gross_amount: Some(gross),
            net_amount,
            ..
        } = self.billing
        else {
            return None;
        };
        if !gross.is_finite()
            || gross < 0.0
            || net_amount != Some(0.0)
            || self.billing_at > now
            || now - self.billing_at > 300
            || crate::timeutil::year_month(now) != crate::timeutil::year_month(self.billing_at)
        {
            return None;
        }
        const ROUTE_RESERVE: u32 = (100 + 1) * 2;
        Some((12_000 - ROUTE_RESERVE).saturating_sub((gross * 1000.).ceil() as u32) / (31 * 6))
    }

    pub fn set_pool_checks(&mut self, checks: crate::free_pool::Checks) {
        self.pool_checks = checks;
    }

    /// Recheck the same queue and billing samples after slow requests or sleep.
    pub fn pool_label_is_current(&self, label: &str, now: u64) -> bool {
        self.pool_decision(now, self.last_payload.free_slots)
            .is_some_and(|decision| decision.label == label)
    }

    fn pool_decision(&self, now: u64, free: u32) -> Option<crate::free_pool::Decision> {
        self.config.router.free_pool.map(|policy| {
            self.pool_checks.decide(
                policy,
                now,
                free,
                self.pool
                    .activity(&self.config.github, now)
                    .map(|a| a.hosted),
                self.manual_pause || self.draining || self.last_error.is_some(),
            )
        })
    }

    pub fn set_credential_flags(&mut self, pat_configured: bool, app_key_configured: bool) {
        self.pat_configured = pat_configured;
        self.app_key_configured = app_key_configured;
    }

    fn set_pause_marker(&mut self, paused: bool) {
        if !self.jit.deferred() {
            return;
        }
        let path = self.work_root.join("paused");
        let result = if paused {
            std::fs::write(path, [])
        } else {
            std::fs::remove_file(path)
        };
        if let Err(e) = result {
            if e.kind() != std::io::ErrorKind::NotFound {
                self.note_publish_failure(e.to_string());
            }
        }
    }

    pub fn pause(&mut self) {
        self.set_pause_marker(true);
        self.manual_pause = true;
        self.draining = false;
    }

    pub fn resume(&mut self) {
        self.set_pause_marker(false);
        self.manual_pause = false;
        self.draining = false;
    }

    pub fn emergency_drain(&mut self) {
        self.set_pause_marker(true);
        self.manual_pause = true;
        self.draining = true;
    }

    /// A failed Docker probe is temporary. Keep worker identities and the
    /// user's pause state intact until the selected engine answers again.
    pub fn set_docker_available(&mut self, available: bool) {
        let down = self.config.runners.os_mode.uses_linux() && !available;
        if down != self.docker_unavailable {
            self.docker_unavailable = down;
            if down {
                self.last_payload.free_slots = 0;
            }
            self.request_sync();
        }
    }

    fn can_manage(&self, worker: &Worker) -> bool {
        !self.docker_unavailable || worker.os != WorkerOs::Linux
    }

    pub fn request_sync(&mut self) {
        self.force_sync = true;
    }

    pub fn apply_config(&mut self, config: Config) -> Result<(), ConfigError> {
        config.validate()?;
        // A storage preference must not reset billing or routing decisions.
        if self.config.cache != config.cache
            && self.config.cache_root() == config.cache_root()
            && self.config
                == (Config {
                    cache: self.config.cache.clone(),
                    ..config.clone()
                })
        {
            self.scaler.apply_config(&config);
            self.config.cache = config.cache;
            return Ok(());
        }
        let changing_fixed = self.config.github.fixed != config.github.fixed;
        if self.config.runners.linux_runtime != config.runners.linux_runtime
            || !config.runners.os_mode.uses_linux()
        {
            self.docker_unavailable = false;
        }
        self.scaler.apply_config(&config);
        self.planner = PublishPlanner::for_router(&config.router);
        if self.config.github != config.github
            || self.config.router.github_auto != config.router.github_auto
            || self.config.router.pool_standby != config.router.pool_standby
            || self.config.router.free_pool != config.router.free_pool
            || self.config.local_label() != config.local_label()
        {
            self.sync_history.clear();
        }
        if self.config.github != config.github
            || self.config.local_label() != config.local_label()
            || self.config.router.free_pool != config.router.free_pool
        {
            self.pool = Default::default();
            self.fixed_retry_at = 0;
            self.last_error = None;
        }
        self.billing = BillingUsage::default();
        self.pool_checks = Default::default();
        self.config = config;
        if changing_fixed {
            self.last_payload = self.build_payload(self.now_hint, false);
            self.pat_configured = false;
            self.app_key_configured = false;
        }
        Ok(())
    }

    pub fn replace_cache_records(&mut self, records: Vec<CacheRecord>) {
        self.cache_entries = records;
    }

    pub fn ingest_remote_jobs(&mut self, jobs: &[crate::github::RemoteJob], now: u64) {
        let today = format_ymd(unix_to_ymd(now));
        if self.distribution_day != today {
            self.distribution = JobDistribution::default();
            self.distribution_day = today.clone();
            self.seen_remote.clear();
        }
        for job in jobs {
            if format_ymd(unix_to_ymd(job.created_unix)) != today {
                continue;
            }
            if !self.seen_remote.insert(job.id.clone()) {
                continue;
            }
            match classify_label(&job.label, &self.config.providers) {
                JobBucket::Local | JobBucket::Unknown => {}
                JobBucket::GithubFree => self.distribution.github_free += 1,
                JobBucket::External => self.distribution.external += 1,
            }
        }
    }

    pub fn tick(&mut self, input: TickInput) -> TickOutcome {
        self.tick_with_access(input, true)
    }

    fn tick_with_access(&mut self, input: TickInput, has_access: bool) -> TickOutcome {
        self.now_hint = input.now;
        let day = format_ymd(unix_to_ymd(input.now));
        if self.distribution_day != day {
            self.distribution = JobDistribution::default();
            self.distribution_day = day;
            self.seen_remote.clear();
        }

        let mut wiped = Vec::new();
        let mut errors = Vec::new();
        let mut stopped = Vec::new();
        let mut spawned = Vec::new();

        self.apply_events(&input.events, input.now, &mut wiped, &mut errors);
        self.reap(&mut wiped, &mut errors);

        let mut directive = self.scaler.observe(&input.sample);
        if !matches!(directive, ScaleDirective::HardStop { .. }) {
            if self.draining {
                directive = ScaleDirective::Pause {
                    reason: PauseReason::Drain,
                };
            } else if self.manual_pause {
                directive = ScaleDirective::Pause {
                    reason: PauseReason::Manual,
                };
            } else if !has_access {
                directive = ScaleDirective::Pause {
                    reason: PauseReason::Access,
                };
            }
        }
        if let ScaleDirective::Allow { max_concurrent } = &mut directive {
            *max_concurrent = (*max_concurrent).min(self.memory_slots(&input.sample));
        }
        self.last_directive = directive.clone();

        let configured_cap = if directive.accept_jobs() {
            directive.max_concurrent()
        } else {
            self.config.runners.max_concurrent
        };
        let goal = FleetGoal {
            accept_jobs: directive.accept_jobs(),
            max_concurrent: configured_cap,
            min_idle: if self.config.github.repositories.is_empty() {
                self.config.runners.min_idle
            } else {
                0
            },
            max_idle: if self.config.github.repositories.is_empty() {
                self.config.runners.max_idle
            } else {
                configured_cap
            },
            os_mode: self.config.runners.os_mode,
        };
        let restarts: Vec<_> = self
            .workers
            .iter()
            .filter(|w| w.restart_when_done && w.state == WorkerState::Idle && self.can_manage(w))
            .map(|w| w.id.clone())
            .collect();
        for id in restarts {
            match self.stop_idle(&id) {
                Ok(()) => stopped.push(id),
                Err(e) => errors.push(e.to_string()),
            }
        }
        if !self.config.github.repositories.is_empty() {
            let expired: Vec<_> = self
                .workers
                .iter()
                .filter(|w| {
                    self.can_manage(w)
                        && w.state == WorkerState::Idle
                        && input.now.saturating_sub(w.started_unix) >= 120
                })
                .map(|w| w.id.clone())
                .collect();
            for id in expired {
                if let Err(e) = self.stop_idle(&id) {
                    errors.push(e.to_string())
                }
            }
        }
        let plan = plan_fleet(&self.workers, &goal);
        for id in plan.stop_ids {
            if self
                .workers
                .iter()
                .any(|w| w.id == id && !self.can_manage(w))
            {
                continue;
            }
            match self.stop_idle(&id) {
                Ok(()) => stopped.push(id),
                Err(err) => errors.push(err.to_string()),
            }
        }
        for id in plan.mark_draining {
            if let Some(worker) = self.workers.iter_mut().find(|worker| worker.id == id) {
                worker.state = WorkerState::Draining;
            }
        }
        let mut requested = Vec::new();
        for os in plan.spawn_os {
            if self.docker_unavailable && os == WorkerOs::Linux {
                continue;
            }
            if self.jit.deferred() {
                requested.push(os);
                continue;
            }
            match self.spawn_worker(os, input.now) {
                Ok(worker) => {
                    spawned.push(worker.id.clone());
                    self.workers.push(worker);
                }
                Err(err) => errors.push(err.to_string()),
            }
        }

        let payload = self.build_payload(input.now, directive.accept_jobs());
        self.last_payload = payload.clone();
        let publish = self
            .planner
            .plan(&payload, input.now, self.force_sync, false)
            .map(|reason| (payload, reason));

        self.samples.push_back(input.sample);
        while self.samples.len() > 60 {
            self.samples.pop_front();
        }
        if let Some(err) = errors.last() {
            self.last_error = Some(err.clone());
        }

        TickOutcome {
            free_slots: self.last_payload.free_slots,
            directive,
            publish,
            spawned,
            requested,
            stopped,
            wiped,
            errors,
        }
    }

    pub fn restart_worker(&mut self, id: &str, now: u64) -> Result<(), RunnerError> {
        let worker = self
            .workers
            .iter()
            .find(|worker| worker.id == id)
            .cloned()
            .ok_or_else(|| RunnerError::UnknownWorker(id.to_string()))?;
        if self.jit.deferred() {
            if let Some(found) = self.workers.iter_mut().find(|candidate| candidate.id == id) {
                found.restart_when_done = true;
                if found.state == WorkerState::Busy {
                    found.state = WorkerState::Draining;
                }
            }
            return Ok(());
        }
        if matches!(worker.state, WorkerState::Busy | WorkerState::Draining) {
            if let Some(found) = self.workers.iter_mut().find(|candidate| candidate.id == id) {
                found.restart_when_done = true;
                found.state = WorkerState::Draining;
            }
            return Ok(());
        }
        self.spawner.stop(&worker, StopMode::Graceful)?;
        self.spawner.wipe_work(&worker.work_dir)?;
        self.workers.retain(|candidate| candidate.id != id);
        let replacement = self.spawn_worker(worker.os, now)?;
        self.workers.push(replacement);
        Ok(())
    }

    pub fn active_cache_paths(&self) -> Vec<PathBuf> {
        self.workers
            .iter()
            .filter_map(|w| {
                let reg = w.registration.as_ref()?;
                Some(self.worker_cache(&w.id, w.os, reg))
            })
            .collect()
    }

    fn worker_cache(&self, id: &str, os: WorkerOs, reg: &crate::runner::Registration) -> PathBuf {
        let namespace = match reg.scope {
            crate::config::Scope::Repo => {
                format!("repo-{}", reg.target.replace('/', "@").to_ascii_lowercase())
            }
            crate::config::Scope::Org => format!("ephemeral-{id}"),
        };
        self.config.cache_root().join(namespace).join(os.as_str())
    }

    pub fn lru_cleanup(&mut self, disk_free_gb: f64, now: u64) -> Result<EvictPlan, CacheError> {
        if !self.config.cache.auto_cleanup {
            return Ok(EvictPlan {
                delete: Vec::new(),
                kept_locked: self
                    .cache_entries
                    .iter()
                    .filter(|r| r.locked)
                    .map(|r| r.path.clone())
                    .collect(),
                bytes_freed: 0,
                bytes_after: self.cache_entries.iter().map(|r| r.size_bytes).sum(),
            });
        }
        let root = self.config.cache_root();
        let config = EvictConfig {
            max_total_bytes: gb_to_bytes(self.config.cache.max_total_gb as f64),
            max_age_secs: self.config.cache.max_age_days.saturating_mul(86_400),
            disk_free_bytes: gb_to_bytes(disk_free_gb),
            disk_watermark_bytes: gb_to_bytes(self.config.cache.disk_free_watermark_gb as f64),
            now_unix: now,
        };
        let active = self.active_cache_paths();
        for entry in &mut self.cache_entries {
            entry.locked |= active
                .iter()
                .any(|p| entry.path.starts_with(p) || p.starts_with(&entry.path));
        }
        let plan = plan_eviction(&self.cache_entries, &config);
        let paths: Vec<_> = plan
            .delete
            .iter()
            .map(|decision| decision.path.clone())
            .collect();
        apply_deletions(&root, &paths)?;
        let doomed: HashSet<_> = paths.into_iter().collect();
        self.cache_entries
            .retain(|entry| !doomed.contains(&entry.path));
        if !doomed.is_empty() {
            self.last_cache_cleanup_unix = Some(now);
        }
        Ok(plan)
    }

    pub fn evict_paths(&mut self, paths: &[PathBuf]) -> Result<Vec<PathBuf>, CacheError> {
        let active = self.active_cache_paths();
        let locked: HashSet<_> = self
            .cache_entries
            .iter()
            .filter(|entry| entry.locked)
            .map(|entry| entry.path.clone())
            .collect();
        let allowed: Vec<_> = paths
            .iter()
            .filter(|path| {
                !locked.contains(*path)
                    && self.cache_entries.iter().any(|entry| entry.path == **path)
                    && !active
                        .iter()
                        .any(|p| path.starts_with(p) || p.starts_with(*path))
            })
            .cloned()
            .collect();
        let deleted = apply_deletions(&self.config.cache_root(), &allowed)?;
        let doomed: HashSet<_> = deleted.iter().cloned().collect();
        self.cache_entries
            .retain(|entry| !doomed.contains(&entry.path));
        Ok(deleted)
    }

    pub fn sync_payload(&mut self, now: u64) -> (RouterPayload, PublishReason) {
        self.force_sync = true;
        let accept = self.last_directive.accept_jobs() && !self.manual_pause && !self.draining;
        let payload = self.build_payload(now, accept);
        self.last_payload = payload.clone();
        (payload, PublishReason::Manual)
    }

    pub fn offline_payload(&self, now: u64) -> RouterPayload {
        let capacity = self.capacity(now);
        RouterPayload {
            capacity,
            offline: true,
            org_variable: self.config.github.scope == crate::config::Scope::Org,
            offline_timeout_sec: self.config.router.offline_timeout_sec,
            blacksmith_budget_usd: if capacity.blacksmith_offline {
                self.config.router.blacksmith_budget_usd
            } else {
                0
            },
            github_enabled: self.config.router.enabled && self.config.router.github_enabled,
            billing_at: 0,
            github_jobs: 0,
            free_slots: 0,
            mac_label: self.config.local_label(),
            overflow_label: if self.config.is_fixed() || self.config.router.free_pool.is_some() {
                crate::free_pool::LOCAL.into()
            } else {
                select_overflow(&self.config.providers, &self.billing).label
            },
            updated_at: now,
        }
    }

    pub fn note_publish_success(&mut self, payload: RouterPayload, now: u64) {
        if self.config.router.github_auto || self.config.router.free_pool.is_some() {
            self.last_payload = payload.clone();
        }
        self.planner.mark_published(payload, now);
        self.force_sync = false;
        if !self.jit.deferred() {
            self.last_error = None;
        }
    }

    pub fn note_publish_failure(&mut self, message: impl Into<String>) {
        self.last_error = Some(message.into());
    }

    pub fn record_sync(&mut self, record: SyncRecord) {
        self.sync_history.push(record);
        if self.sync_history.len() > 50 {
            let extra = self.sync_history.len() - 50;
            self.sync_history.drain(0..extra);
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let sample = self.samples.back();
        let mut groups: Vec<CacheGroupView> = Vec::new();
        for entry in &self.cache_entries {
            let kind = entry.kind.as_str();
            if let Some(group) = groups.iter_mut().find(|group| group.kind == kind) {
                group.bytes += entry.size_bytes;
                group.entries += 1;
            } else {
                groups.push(CacheGroupView {
                    kind: kind.into(),
                    bytes: entry.size_bytes,
                    entries: 1,
                });
            }
        }
        let (billing_percent, billing_used_minutes, billing_included_minutes, billing_net_amount) =
            match &self.billing {
                BillingUsage::Available {
                    percent,
                    used_minutes,
                    net_amount,
                    included_minutes,
                    ..
                } => (
                    Some(*percent),
                    Some(*used_minutes),
                    Some(*included_minutes),
                    *net_amount,
                ),
                BillingUsage::Unavailable { .. } => (None, None, None, None),
            };
        let auth_mode = match self.config.github.auth_mode {
            crate::config::AuthMode::GithubApp => "github_app",
            crate::config::AuthMode::Pat => "pat",
            crate::config::AuthMode::Fixed => "fixed",
        };
        let activity = self.pool.activity(&self.config.github, self.now_hint);
        Snapshot {
            free_pool: self.pool_decision(self.now_hint, self.last_payload.free_slots),
            queue_sampled_at: activity.as_ref().map(|a| a.at),
            local_queued: activity.as_ref().map(|a| a.local),
            hosted_jobs: activity.map(|a| a.hosted),
            reservations: if self.config.router.enabled && !self.config.router.publish_state {
                priority::Reservations::read(&self.work_root, self.now_hint)
            } else {
                None
            },
            repositories: self.pool.views(&self.config.github, &self.workers),
            cpu_percent: sample.map(|item| item.cpu_percent).unwrap_or(0.0),
            mem_used_percent: sample.map(|item| item.mem_used_percent).unwrap_or(0.0),
            mem_pressure: sample
                .map(|item| item.mem_pressure.as_str().to_string())
                .unwrap_or_else(|| "normal".into()),
            disk_free_gb: sample.map(|item| item.disk_free_gb).unwrap_or(0.0),
            disk_total_gb: sample.map(|item| item.disk_total_gb).unwrap_or(0.0),
            user_active: sample.map(|item| item.user_active).unwrap_or(false),
            history: self
                .samples
                .iter()
                .map(|item| HistoryPoint {
                    at_unix: item.at_unix,
                    cpu_percent: item.cpu_percent,
                    mem_used_percent: item.mem_used_percent,
                    disk_free_gb: item.disk_free_gb,
                })
                .collect(),
            active_slots: self
                .workers
                .iter()
                .filter(|worker| matches!(worker.state, WorkerState::Busy | WorkerState::Draining))
                .count() as u32,
            idle_slots: self
                .workers
                .iter()
                .filter(|worker| worker.state == WorkerState::Idle)
                .count() as u32,
            workers: self
                .workers
                .iter()
                .map(|worker| worker_view(worker, self.now_hint, &self.config.github))
                .collect(),
            max_concurrent: self.config.runners.max_concurrent,
            concurrency_cap: self.last_directive.max_concurrent(),
            free_slots: self.last_payload.free_slots,
            paused: !self.last_directive.accept_jobs() || self.manual_pause || self.draining,
            manual_pause: self.manual_pause,
            docker_unavailable: self.docker_unavailable,
            draining: self.draining,
            pause_reason: self
                .last_directive
                .reason()
                .map(|reason| reason.as_str().into()),
            distribution: self.distribution.clone(),
            cache: CacheView {
                total_bytes: self
                    .cache_entries
                    .iter()
                    .map(|entry| entry.size_bytes)
                    .sum(),
                max_bytes: gb_to_bytes(self.config.cache.max_total_gb as f64),
                last_cleanup_unix: self.last_cache_cleanup_unix,
                groups,
                entries: self
                    .cache_entries
                    .iter()
                    .map(|entry| CacheEntryView {
                        path: entry.path.display().to_string(),
                        kind: entry.kind.as_str().into(),
                        size_bytes: entry.size_bytes,
                        last_access_unix: entry.last_access_unix,
                        locked: entry.locked,
                    })
                    .collect(),
            },
            billing_percent,
            billing_used_minutes,
            billing_net_amount,
            billing_included_minutes,
            billing_note: self.billing.note(),
            overflow_label: self.last_payload.overflow_label.clone(),
            mac_label: self.last_payload.mac_label.clone(),
            state_json: self.last_payload.to_json(),
            sync_history: self.sync_history.clone(),
            route_yaml: self.config.route_yaml(),
            config: self.config.clone(),
            last_error: self
                .last_error
                .clone()
                .or_else(|| self.pool.fixed_warning()),
            credentials: CredentialStatus {
                auth_mode: auth_mode.into(),
                pat_configured: self.pat_configured,
                app_key_configured: self.app_key_configured,
            },
            now_unix: self.now_hint,
        }
    }

    fn capacity(&self, now: u64) -> Capacity {
        let policy = &self.config.router;
        let activity = self.pool.activity(&self.config.github, now);
        let jobs = activity.as_ref().map(|a| a.hosted);
        let room = |limit: Option<u32>, counts: Option<crate::github::JobCounts>| {
            limit
                .map(|n| counts.map_or(0, |c| n.saturating_sub(c.running).saturating_sub(c.queued)))
        };
        Capacity {
            sampled_at: if policy.github_max_concurrent.is_some()
                || policy.blacksmith_max_concurrent.is_some()
            {
                activity.map(|a| a.at)
            } else {
                None
            },
            github: room(policy.github_max_concurrent, jobs.map(|j| j.github)),
            blacksmith: room(policy.blacksmith_max_concurrent, jobs.map(|j| j.blacksmith)),
            retry_seconds: policy.retry_seconds,
            blacksmith_offline: policy.enabled
                && policy.blacksmith_enabled
                && policy.blacksmith_offline
                && !self.manual_pause,
        }
    }

    fn build_payload(&self, now: u64, accept_jobs: bool) -> RouterPayload {
        let mut payload = RouterPayload {
            capacity: self.capacity(now),
            github_enabled: self.config.router.enabled && self.config.router.github_enabled,
            offline: false,
            org_variable: self.config.github.scope == crate::config::Scope::Org,
            offline_timeout_sec: self.config.router.offline_timeout_sec,
            blacksmith_budget_usd: if self.config.router.enabled
                && self.config.router.blacksmith_enabled
                && !self.manual_pause
                && !self.draining
            {
                self.config.router.blacksmith_budget_usd
            } else {
                0
            },
            billing_at: self.billing_at,
            github_jobs: if self.config.router.enabled && self.config.router.github_enabled {
                self.github_jobs(now)
            } else {
                0
            },
            free_slots: if (self.config.router.enabled && !self.config.router.mac_enabled)
                || (self.docker_unavailable && !self.config.github.repositories.is_empty())
            {
                0
            } else if accept_jobs && !self.config.github.repositories.is_empty() {
                self.last_directive
                    .max_concurrent()
                    .saturating_sub(self.workers.len() as u32)
            } else if accept_jobs {
                self.workers
                    .iter()
                    .filter(|worker| worker.state == WorkerState::Idle && self.can_manage(worker))
                    .count() as u32
            } else {
                0
            },
            mac_label: self.config.local_label(),
            overflow_label: select_overflow(&self.config.providers, &self.billing).label,
            updated_at: now,
        };
        if self.config.is_fixed() {
            payload.overflow_label = payload.mac_label.clone();
        } else if let Some(pool) = self.pool_decision(now, payload.free_slots) {
            payload.overflow_label = pool.label;
        }
        payload
    }

    fn apply_events(
        &mut self,
        events: &[JobEvent],
        now: u64,
        wiped: &mut Vec<PathBuf>,
        errors: &mut Vec<String>,
    ) {
        for event in events {
            match event {
                JobEvent::Start {
                    worker_id,
                    job_name,
                } => {
                    let Some(worker) = self
                        .workers
                        .iter_mut()
                        .find(|worker| &worker.id == worker_id)
                    else {
                        errors.push(format!("unknown worker {worker_id}"));
                        continue;
                    };
                    if !matches!(worker.state, WorkerState::Idle | WorkerState::Pending) {
                        errors.push(format!("worker {worker_id} is not idle"));
                        continue;
                    }
                    worker.state = WorkerState::Busy;
                    worker.job_name = Some(job_name.clone());
                    worker.job_started_unix = Some(now);
                    if self
                        .config
                        .github
                        .fixed
                        .as_ref()
                        .is_some_and(|f| f.per_repository())
                    {
                        if let Some(reg) = &worker.registration {
                            self.pool.fixed_started(&reg.target, now);
                        }
                    }
                    self.distribution.local += 1;
                }
                JobEvent::Finish { worker_id } => {
                    if self.config.is_fixed() {
                        if let Some(worker) = self.workers.iter_mut().find(|w| &w.id == worker_id) {
                            worker.job_name = None;
                            worker.job_started_unix = None;
                            worker.state = WorkerState::Idle;
                        }
                        continue;
                    }
                    let Some(worker) = self
                        .workers
                        .iter()
                        .find(|worker| &worker.id == worker_id)
                        .cloned()
                    else {
                        errors.push(format!("unknown worker {worker_id}"));
                        continue;
                    };
                    match self.spawner.wipe_work(&worker.work_dir) {
                        Ok(()) => wiped.push(worker.work_dir),
                        Err(err) => errors.push(err.to_string()),
                    }
                    self.workers.retain(|candidate| &candidate.id != worker_id);
                }
            }
        }
    }

    fn reap(&mut self, wiped: &mut Vec<PathBuf>, errors: &mut Vec<String>) {
        let dead: Vec<Worker> = self
            .workers
            .iter()
            .filter(|worker| self.can_manage(worker) && !self.spawner.is_alive(worker))
            .cloned()
            .collect();
        for worker in dead {
            match self.spawner.wipe_work(&worker.work_dir) {
                Ok(()) => wiped.push(worker.work_dir.clone()),
                Err(err) => errors.push(err.to_string()),
            }
            self.workers.retain(|candidate| candidate.id != worker.id);
        }
    }

    fn stop_idle(&mut self, id: &str) -> Result<(), RunnerError> {
        let worker = self
            .workers
            .iter()
            .find(|worker| worker.id == id)
            .cloned()
            .ok_or_else(|| RunnerError::UnknownWorker(id.to_string()))?;
        if worker.state != WorkerState::Idle {
            return Err(RunnerError::RefusingToStopBusy(id.to_string()));
        }
        self.spawner.stop(&worker, StopMode::Graceful)?;
        self.spawner.wipe_work(&worker.work_dir)?;
        self.workers.retain(|candidate| candidate.id != id);
        Ok(())
    }

    fn spawn_worker(&mut self, os: WorkerOs, now: u64) -> Result<Worker, RunnerError> {
        self.id_counter += 1;
        let id = format!("w{}", self.id_counter);
        let labels = runner_labels(&self.config.local_label(), os);
        let jit = self.jit.mint(&id, &labels)?;
        self.launch(id, os, now, labels, jit, None)
    }

    fn launch(
        &mut self,
        id: String,
        os: WorkerOs,
        now: u64,
        labels: Vec<String>,
        jit: String,
        registration: Option<crate::runner::Registration>,
    ) -> Result<Worker, RunnerError> {
        let work_dir = self.work_root.join(&id).join("_work");
        assert_safe_work_dir(&work_dir)?;
        std::fs::create_dir(work_dir.parent().unwrap())?;
        std::fs::create_dir(&work_dir)?;
        let mut cache_root = self.config.cache_root();
        if let Some(reg) = &registration {
            cache_root = self.worker_cache(&id, os, reg);
            std::fs::create_dir_all(&cache_root)?;
        }
        let memory_gb = self.config.runners.container_memory_gb;
        let heap = self.config.runners.node_max_old_space_mb;
        let plan = match os {
            WorkerOs::Linux => LaunchPlan::Linux(LinuxLaunch {
                worker_id: id.clone(),
                runtime: self.config.runners.linux_runtime,
                image: self.runner_image.clone(),
                memory_gb,
                node_max_old_space_mb: heap,
                platform: self.config.runners.container_platform.clone(),
                cache_root: cache_root.clone(),
                work_dir: work_dir.clone(),
                jit_config: jit,
                labels,
            }),
            WorkerOs::Macos => LaunchPlan::Macos(MacosLaunch {
                worker_id: id.clone(),
                runner_script: self.runner_script.clone(),
                work_dir: work_dir.clone(),
                jit_config: jit,
                node_max_old_space_mb: heap,
                cache_root: cache_root.clone(),
                labels,
            }),
        };
        let plan = if self.config.github.fixed.is_some() {
            let LaunchPlan::Linux(linux) = plan else {
                return Err(RunnerError::Spawn("Fixed runners require Linux.".into()));
            };
            let (target, identity) = crate::fixed::bindings(&self.config.github)
                .into_iter()
                .find_map(|b| {
                    b.slots
                        .iter()
                        .find(|slot| {
                            slot.name() == id
                                && registration.as_ref().is_some_and(|r| {
                                    r.runner_id == slot.runner_id
                                        && r.target == b.name
                                        && r.scope == b.scope()
                                })
                        })
                        .map(|s| (b, s))
                })
                .ok_or_else(|| RunnerError::Spawn("Missing fixed runner identity.".into()))?;
            let repositories = crate::fixed::repositories(&self.config.github)
                .into_iter()
                .filter(|(name, _)| target.group.is_some() || *name == target.name)
                .map(|(name, id)| crate::fixed::RepositoryRef {
                    name: name.to_owned(),
                    id,
                })
                .collect();
            LaunchPlan::Fixed {
                linux,
                identity: identity.clone(),
                storage_id: target.storage_id(),
                repositories,
            }
        } else {
            plan
        };
        let spawned = self.spawner.spawn(&plan)?;
        Ok(Worker {
            id,
            os,
            state: if registration.is_some() {
                WorkerState::Pending
            } else {
                WorkerState::Idle
            },
            registration,
            memory_limit_mb: memory_gb as u64 * 1024,
            memory_used_mb: 0,
            work_dir,
            job_name: None,
            started_unix: now,
            job_started_unix: None,
            handle: spawned.handle,
            restart_when_done: false,
            runtime: self.config.runners.linux_runtime,
        })
    }
}

fn worker_view(worker: &Worker, now: u64, github: &crate::config::GithubConfig) -> WorkerView {
    let started = if matches!(worker.state, WorkerState::Busy | WorkerState::Draining) {
        worker.job_started_unix.unwrap_or(worker.started_unix)
    } else {
        worker.started_unix
    };
    let status = match worker.state {
        WorkerState::Pending => "pending",
        WorkerState::Idle => "idle",
        WorkerState::Busy => "busy",
        WorkerState::Draining => "draining",
        WorkerState::Exited => "exited",
    };
    let mut repository = worker
        .registration
        .as_ref()
        .map(|r| r.target.clone())
        .unwrap_or_default();
    if github.fixed.as_ref().and_then(|r| r.group()).is_some()
        && matches!(worker.state, WorkerState::Busy | WorkerState::Draining)
    {
        // Keep the registration scoped to the organization. Only the view
        // shows a job's actual repository, from the reviewed allowlist.
        let name = crate::runner::claimed_repository(worker);
        if let Some((approved, _)) = crate::fixed::repositories(github)
            .into_iter()
            .find(|(r, _)| r.eq_ignore_ascii_case(&name))
        {
            repository = approved.to_owned();
        }
    }
    WorkerView {
        repository,
        id: worker.id.clone(),
        os: worker.os.as_str().into(),
        status: status.into(),
        job_name: worker.job_name.clone(),
        elapsed_sec: now.saturating_sub(started),
        memory_used_mb: worker.memory_used_mb,
        memory_limit_mb: worker.memory_limit_mb,
        started_unix: worker.started_unix,
    }
}

fn default_runner_script() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local/share/minirunner/actions-runner/run.sh")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::CacheKind;
    use crate::github::RemoteJob;
    use crate::runner::{MockSpawner, StaticJit, StopMode};

    fn engine_in(dir: &std::path::Path, config: Config) -> Engine<MockSpawner, StaticJit> {
        Engine::new(
            config,
            MockSpawner::default(),
            StaticJit("test-jit".into()),
            dir.join("work"),
        )
        .unwrap()
    }

    fn input(now: u64, sample: Sample, events: Vec<JobEvent>) -> TickInput {
        TickInput {
            now,
            sample,
            events,
        }
    }

    #[test]
    fn slim_policy_tracks_preference_and_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        engine.config.router.enabled = true;
        engine.config.router.blacksmith_enabled = true;
        engine.config.router.blacksmith_budget_usd = 3;
        engine.config.router.offline_timeout_sec = 45;
        engine.config.router.mac_enabled = false;
        engine.config.github.repositories = vec!["owner/repo".into()];
        let state = engine.build_payload(100, true);
        assert_eq!(state.free_slots, 0);
        assert_eq!(state.blacksmith_budget_usd, 3);
        assert_eq!(state.offline_timeout_sec, 45);
        assert!(state.github_enabled);
        let offline = engine.offline_payload(101);
        assert_eq!(offline.blacksmith_budget_usd, 0);
        assert!(offline.offline && offline.github_enabled);
        assert!(!offline.materially_eq(&state));
        engine.config.router.blacksmith_offline = true;
        assert_eq!(engine.offline_payload(102).blacksmith_budget_usd, 3);
        engine.pause();
        assert_eq!(engine.offline_payload(103).blacksmith_budget_usd, 0);
    }

    #[test]
    fn hosted_jobs_require_fresh_monthly_headroom() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        engine.config.router.enabled = true;
        engine.config.router.github_enabled = true;
        let now = 1_704_067_200;
        assert_eq!(engine.github_jobs(now), 0);
        for (gross, expected) in [
            (None, 0),
            (Some(11.20), 3),
            (Some(11.612), 1),
            (Some(11.613), 0),
            (Some(11.80), 0),
            (Some(12.), 0),
        ] {
            engine.set_billing(BillingUsage::Available {
                gross_amount: gross,
                net_amount: Some(0.),
                used_minutes: 0.,
                included_minutes: 2000.,
                percent: 0.,
            });
            engine.billing_at = now;
            assert_eq!(engine.build_payload(now, true).github_jobs, expected);
            assert_eq!(engine.github_jobs(now + 301), 0);
            engine.billing_at = now - 1;
            assert_eq!(engine.github_jobs(now), 0);
        }
    }

    #[test]
    fn scaling_routing_drain_and_shutdown_payload() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        engine.set_billing(BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: 100.0,
            included_minutes: 2_000.0,
            percent: 5.0,
        });
        engine.billing_at = 1_000;

        let first = engine.tick(input(1_000, Sample::healthy(1_000), vec![]));
        assert_eq!(first.spawned.len(), 1);
        assert_eq!(first.free_slots, 1);
        let (payload, reason) = first.publish.expect("initial publish");
        assert_eq!(reason, PublishReason::Initial);
        assert_eq!(payload.free_slots, 1);
        assert_eq!(payload.overflow_label, "ubuntu-latest");
        assert_eq!(payload.mac_label, "minirunner-linux");
        engine.note_publish_success(payload, 1_000);

        let quiet = engine.tick(input(1_010, Sample::healthy(1_010), vec![]));
        assert!(quiet.publish.is_none());
        assert_eq!(quiet.free_slots, 1);

        let id = engine.workers()[0].id.clone();
        let started = engine.tick(input(
            1_020,
            Sample::healthy(1_020),
            vec![JobEvent::Start {
                worker_id: id.clone(),
                job_name: "next-build".into(),
            }],
        ));
        assert_eq!(started.free_slots, 1);
        assert_eq!(engine.workers().len(), 2);
        assert!(started.publish.is_none());
        assert_eq!(engine.snapshot().distribution.local, 1);

        let spare = engine
            .workers()
            .iter()
            .find(|worker| worker.state == WorkerState::Idle)
            .unwrap()
            .id
            .clone();
        let full = engine.tick(input(
            1_030,
            Sample::healthy(1_030),
            vec![JobEvent::Start {
                worker_id: spare,
                job_name: "next-lint".into(),
            }],
        ));
        assert_eq!(full.free_slots, 0);
        let (payload, reason) = full.publish.unwrap();
        assert_eq!(reason, PublishReason::Change);
        assert_eq!(payload.free_slots, 0);
        engine.note_publish_success(payload, 1_030);

        engine.set_billing(BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: 1_800.0,
            included_minutes: 2_000.0,
            percent: 90.0,
        });
        // Only the percentage changed, not the sample's publication timestamp.
        engine.billing_at = 1_000;
        let overflow = engine.tick(input(1_040, Sample::healthy(1_040), vec![]));
        assert!(overflow.publish.is_none());
        assert_eq!(overflow.free_slots, 0);
        assert_eq!(engine.snapshot().overflow_label, "ubuntu-latest");

        engine.emergency_drain();
        let drained = engine.tick(input(1_050, Sample::healthy(1_050), vec![]));
        assert!(drained.stopped.is_empty());
        assert!(engine
            .workers()
            .iter()
            .all(|worker| worker.state == WorkerState::Draining));
        assert_eq!(drained.free_slots, 0);
        assert!(engine.spawner().stopped.is_empty());

        let offline = engine.offline_payload(1_060);
        assert_eq!(offline.free_slots, 0);
        assert_eq!(offline.overflow_label, "ubuntu-latest");
        let json = offline.to_json();
        assert!(json.contains("\"free_slots\":0"));
    }

    #[test]
    fn docker_outage_keeps_native_workers_available_and_skips_new_linux_workers() {
        let temp = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.runners.os_mode = crate::config::OsMode::Both;
        cfg.runners.min_idle = 2;
        cfg.runners.max_idle = 2;
        let mut e = engine_in(temp.path(), cfg);
        e.set_docker_available(false);
        let tick = e.tick(input(1, Sample::healthy(1), vec![]));
        assert_eq!(tick.spawned.len(), 1);
        assert_eq!(e.workers()[0].os, WorkerOs::Macos);
        assert_eq!(tick.free_slots, 1);
        e.set_docker_available(true);
        let tick = e.tick(input(2, Sample::healthy(2), vec![]));
        assert_eq!(tick.spawned.len(), 1);
        assert_eq!(e.workers()[1].os, WorkerOs::Linux);
        assert_eq!(tick.free_slots, 2);
    }

    #[test]
    fn resource_pause_stops_idle_gracefully_and_disk_floor_is_immediate() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        let started = engine.tick(input(2_000, Sample::healthy(2_000), vec![]));
        engine.note_publish_success(started.publish.unwrap().0, 2_000);
        let idle_id = engine.workers()[0].id.clone();

        let mut hot = Sample::healthy(2_010);
        hot.cpu_percent = 95.0;
        assert!(engine
            .tick(input(2_010, hot.clone(), vec![]))
            .directive
            .accept_jobs());
        hot.at_unix = 2_020;
        assert!(engine
            .tick(input(2_020, hot.clone(), vec![]))
            .directive
            .accept_jobs());
        hot.at_unix = 2_030;
        let paused = engine.tick(input(2_030, hot, vec![]));
        assert_eq!(
            paused.directive,
            ScaleDirective::Pause {
                reason: PauseReason::Cpu
            }
        );
        assert_eq!(paused.free_slots, 0);
        assert_eq!(paused.stopped, vec![idle_id]);
        assert_eq!(engine.spawner().stopped[0].1, StopMode::Graceful);

        engine.resume();
        let mut recovered = Sample::healthy(2_040);
        engine.tick(input(2_040, recovered.clone(), vec![]));
        recovered.at_unix = 2_050;
        engine.tick(input(2_050, recovered.clone(), vec![]));
        recovered.at_unix = 2_060;
        let resumed = engine.tick(input(2_060, recovered, vec![]));
        assert!(resumed.directive.accept_jobs());
        assert_eq!(resumed.free_slots, 1);

        let mut low = Sample::healthy(2_070);
        low.disk_free_gb = 8.0;
        let stopped = engine.tick(input(2_070, low, vec![]));
        assert_eq!(
            stopped.directive,
            ScaleDirective::HardStop {
                reason: PauseReason::DiskFloor
            }
        );
        assert_eq!(stopped.free_slots, 0);
        assert_eq!(stopped.stopped.len(), 1);
    }

    #[test]
    fn restart_keeps_busy_jobs_and_finish_wipes_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        engine.tick(input(3_000, Sample::healthy(3_000), vec![]));
        let id = engine.workers()[0].id.clone();
        engine.restart_worker(&id, 3_001).unwrap();
        assert_eq!(engine.spawner().stopped.len(), 1);
        assert_eq!(engine.spawner().stopped[0].1, StopMode::Graceful);
        assert_ne!(engine.workers()[0].id, id);

        let idle = engine.workers()[0].id.clone();
        engine.tick(input(
            3_010,
            Sample::healthy(3_010),
            vec![JobEvent::Start {
                worker_id: idle.clone(),
                job_name: "test".into(),
            }],
        ));
        let before_stops = engine.spawner().stopped.len();
        engine.restart_worker(&idle, 3_011).unwrap();
        assert_eq!(engine.spawner().stopped.len(), before_stops);
        assert!(engine.workers().iter().any(|worker| {
            worker.id == idle && worker.state == WorkerState::Draining && worker.restart_when_done
        }));

        let finished = engine.tick(input(
            3_020,
            Sample::healthy(3_020),
            vec![JobEvent::Finish {
                worker_id: idle.clone(),
            }],
        ));
        assert!(finished.wiped.iter().any(|path| path.ends_with("_work")));
        assert!(engine.workers().iter().all(|worker| worker.id != idle));
        assert_eq!(finished.free_slots, 1);
    }

    #[test]
    fn auto_cleanup_can_be_paused_without_disabling_disk_protection() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let stale = cache.join("repo-a/linux");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join("data"), b"keep").unwrap();
        let mut config = Config::default();
        config.cache.root_dir = cache.display().to_string();
        config.cache.auto_cleanup = false;
        let mut engine = engine_in(dir.path(), config.clone());
        engine.replace_cache_records(crate::cache::scan_cache_dir(&cache, &[]).unwrap());
        let now = crate::timeutil::now_unix();
        let plan = engine.lru_cleanup(1., now).unwrap();
        assert!(plan.delete.is_empty() && stale.exists());
        assert!(engine.snapshot().cache.last_cleanup_unix.is_none());
        let mut sample = Sample::healthy(now);
        sample.disk_free_gb = 1.;
        assert!(!engine
            .tick(input(now, sample, vec![]))
            .directive
            .accept_jobs());
        config.cache.auto_cleanup = true;
        engine.apply_config(config).unwrap();
        assert_eq!(engine.lru_cleanup(1., now).unwrap().delete.len(), 1);
        assert!(!stale.exists());
        assert_eq!(engine.snapshot().cache.last_cleanup_unix, Some(now));
    }

    #[test]
    fn lru_cleanup_keeps_locked_entries_and_user_cap_limits_idle_workers() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let locked = cache.join("cargo/locked");
        let stale = cache.join("pnpm/stale");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(locked.join("data"), b"keep-me").unwrap();
        std::fs::write(stale.join("data"), b"evict-me").unwrap();

        let mut config = Config::default();
        config.cache.root_dir = cache.display().to_string();
        config.scaling.pause_when_user_active = true;
        config.runners.min_idle = 2;
        config.runners.max_idle = 2;
        let mut engine = engine_in(dir.path(), config);
        engine.replace_cache_records(vec![
            CacheRecord {
                path: locked.clone(),
                kind: CacheKind::Cargo,
                size_bytes: 8,
                last_access_unix: 1,
                locked: true,
            },
            CacheRecord {
                path: stale.clone(),
                kind: CacheKind::Pnpm,
                size_bytes: 8,
                last_access_unix: 1,
                locked: false,
            },
        ]);
        let plan = engine.lru_cleanup(80.0, 20 * 86_400).unwrap();
        assert!(plan.delete.iter().any(|decision| decision.path == stale));
        assert!(plan.kept_locked.iter().any(|path| path == &locked));
        assert!(!stale.exists());
        assert!(locked.exists());

        let mut active = Sample::healthy(4_000);
        active.user_active = true;
        let tick = engine.tick(input(4_000, active, vec![]));
        assert_eq!(tick.directive, ScaleDirective::Allow { max_concurrent: 1 });
        assert_eq!(tick.spawned.len(), 1);
        assert_eq!(tick.free_slots, 1);
    }

    #[test]
    fn remote_jobs_are_bucketed_once_per_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        let jobs = vec![
            RemoteJob {
                id: "1".into(),
                label: "ubuntu-latest".into(),
                created_unix: 1_704_067_200,
            },
            RemoteJob {
                id: "2".into(),
                label: "other-worker".into(),
                created_unix: 1_704_067_200,
            },
            RemoteJob {
                id: "1".into(),
                label: "ubuntu-latest".into(),
                created_unix: 1_704_067_200,
            },
        ];
        engine.ingest_remote_jobs(&jobs, 1_704_067_200);
        assert_eq!(engine.snapshot().distribution.github_free, 1);
        assert_eq!(engine.snapshot().distribution.external, 1);
        assert_eq!(
            classify_label("minirunner-linux", &Config::default().providers),
            JobBucket::Local
        );
    }

    #[test]
    fn heartbeat_publishes_when_nothing_else_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        let first = engine.tick(input(5_000, Sample::healthy(5_000), vec![]));
        engine.note_publish_success(first.publish.unwrap().0, 5_000);
        let heartbeat = engine.tick(input(5_120, Sample::healthy(5_120), vec![]));
        let (_, reason) = heartbeat.publish.expect("heartbeat");
        assert_eq!(reason, PublishReason::Heartbeat);
        assert_eq!(heartbeat.free_slots, 1);
    }

    #[test]
    fn low_available_memory_blocks_another_worker() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = engine_in(dir.path(), Config::default());
        let mut tight = Sample::healthy(6_000);
        tight.available_memory_gb = 5.0;
        let tick = engine.tick(input(6_000, tight, vec![]));
        assert!(tick.spawned.is_empty());
        assert_eq!(engine.snapshot().concurrency_cap, 0);
        let mut room = Sample::healthy(6010);
        room.available_memory_gb = 8.0;
        engine.tick(input(6010, room, vec![]));
        assert_eq!(engine.snapshot().concurrency_cap, 1);
        engine.tick(input(6020, Sample::healthy(6020), vec![]));
        assert_eq!(engine.snapshot().concurrency_cap, 2);
    }
}
