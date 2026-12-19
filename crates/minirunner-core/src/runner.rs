//! Runner fleet planning and command builders.
//!
//! Registration is JIT-only and ephemeral. There is no long-lived registration token
//! path: public repositories must not be able to land a job on this machine, and each
//! job's `_work` directory is wiped when the runner exits. In-flight jobs are never killed.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{LinuxRuntime, OsMode};

pub const DEFAULT_RUNNER_IMAGE: &str = "ghcr.io/actions/actions-runner@sha256:c42d2486c3e48af611257202bf1616cceaa916d5b56d5a1c84a5a138d206e84f";

#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("refusing to stop in-flight worker {0}")]
    RefusingToStopBusy(String),
    #[error("missing JIT config. Connect a GitHub PAT or GitHub App key in the Keychain")]
    MissingJitConfig,
    #[error("unknown worker {0}")]
    UnknownWorker(String),
    #[error("unsafe work directory {0}")]
    UnsafePath(String),
    #[error("runner spawn: {0}")]
    Spawn(String),
    #[error("runner io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOs {
    Linux,
    Macos,
}

impl WorkerOs {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Pending,
    Idle,
    Busy,
    Draining,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopMode {
    Graceful,
    Kill,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub registration: Option<Registration>,
    pub id: String,
    pub os: WorkerOs,
    pub state: WorkerState,
    pub memory_limit_mb: u64,
    pub memory_used_mb: u64,
    pub work_dir: PathBuf,
    pub job_name: Option<String>,
    pub started_unix: u64,
    pub job_started_unix: Option<u64>,
    pub handle: String,
    pub restart_when_done: bool,
    pub runtime: LinuxRuntime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxLaunch {
    pub worker_id: String,
    pub runtime: LinuxRuntime,
    pub image: String,
    pub memory_gb: u32,
    pub node_max_old_space_mb: u32,
    pub platform: String,
    pub cache_root: PathBuf,
    pub work_dir: PathBuf,
    pub jit_config: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacosLaunch {
    pub worker_id: String,
    pub runner_script: PathBuf,
    pub work_dir: PathBuf,
    pub jit_config: String,
    pub node_max_old_space_mb: u32,
    pub cache_root: PathBuf,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlan {
    Linux(LinuxLaunch),
    Macos(MacosLaunch),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawned {
    pub handle: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetGoal {
    pub accept_jobs: bool,
    pub max_concurrent: u32,
    pub min_idle: u32,
    pub max_idle: u32,
    pub os_mode: OsMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetPlan {
    pub spawn_os: Vec<WorkerOs>,
    pub stop_ids: Vec<String>,
    pub mark_draining: Vec<String>,
}

pub trait Spawner {
    fn spawn(&mut self, plan: &LaunchPlan) -> Result<Spawned, RunnerError>;
    fn stop(&mut self, worker: &Worker, mode: StopMode) -> Result<(), RunnerError>;
    fn wipe_work(&mut self, work_dir: &Path) -> Result<(), RunnerError>;
    fn is_alive(&self, worker: &Worker) -> bool;
}

pub trait JitSource {
    fn mint(&mut self, worker_id: &str, labels: &[String]) -> Result<String, RunnerError>;
    fn deferred(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone)]
pub struct StaticJit(pub String);

impl JitSource for StaticJit {
    fn mint(&mut self, _worker_id: &str, _labels: &[String]) -> Result<String, RunnerError> {
        if self.0.trim().is_empty() {
            Err(RunnerError::MissingJitConfig)
        } else {
            Ok(self.0.clone())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub scope: crate::config::Scope,
    pub target: String,
    pub runner_id: u64,
}

#[derive(Debug, Default)]
pub struct OnDemandJit;

impl JitSource for OnDemandJit {
    fn deferred(&self) -> bool {
        true
    }
    fn mint(&mut self, _: &str, _: &[String]) -> Result<String, RunnerError> {
        Err(RunnerError::MissingJitConfig)
    }
}

#[derive(Debug)]
pub struct MockSpawner {
    pub spawned: Vec<LaunchPlan>,
    pub stopped: Vec<(String, StopMode)>,
    pub wiped: Vec<PathBuf>,
    pub alive: bool,
    next: u64,
}

impl Default for MockSpawner {
    fn default() -> Self {
        Self {
            spawned: Vec::new(),
            stopped: Vec::new(),
            wiped: Vec::new(),
            alive: true,
            next: 0,
        }
    }
}

impl Spawner for MockSpawner {
    fn spawn(&mut self, plan: &LaunchPlan) -> Result<Spawned, RunnerError> {
        self.next += 1;
        self.spawned.push(plan.clone());
        Ok(Spawned {
            handle: format!("mock-{}", self.next),
        })
    }

    fn stop(&mut self, worker: &Worker, mode: StopMode) -> Result<(), RunnerError> {
        if matches!(worker.state, WorkerState::Busy | WorkerState::Draining) {
            return Err(RunnerError::RefusingToStopBusy(worker.id.clone()));
        }
        self.stopped.push((worker.id.clone(), mode));
        Ok(())
    }

    fn wipe_work(&mut self, work_dir: &Path) -> Result<(), RunnerError> {
        assert_safe_work_dir(work_dir)?;
        self.wiped.push(work_dir.to_path_buf());
        if work_dir.exists() {
            std::fs::remove_dir_all(work_dir)?;
        }
        std::fs::create_dir_all(work_dir)?;
        Ok(())
    }

    fn is_alive(&self, _worker: &Worker) -> bool {
        self.alive
    }
}

#[derive(Debug, Clone)]
pub struct CommandSpawner {
    pub docker_bin: String,
}

impl Default for CommandSpawner {
    fn default() -> Self {
        Self {
            docker_bin: resolve_tool("docker"),
        }
    }
}

pub fn resolve_tool(name: &str) -> String {
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let path = std::path::Path::new(dir).join(name);
        if path.is_file() {
            return path.display().to_string();
        }
    }
    if name == "docker" {
        let desktop = "/Applications/Docker.app/Contents/Resources/bin/docker";
        if Path::new(desktop).is_file() {
            return desktop.into();
        }
    }
    name.to_string()
}

fn docker_args(runtime: LinuxRuntime, args: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(context) = runtime.docker_context() {
        out.push("--context".into());
        out.push(context.into());
    }
    out.extend(args.iter().map(|arg| (*arg).to_string()));
    out
}

impl Spawner for CommandSpawner {
    fn spawn(&mut self, plan: &LaunchPlan) -> Result<Spawned, RunnerError> {
        let dir = match plan {
            LaunchPlan::Linux(l) => &l.work_dir,
            LaunchPlan::Macos(m) => &m.work_dir,
        };
        install_hooks(dir)?;
        match plan {
            LaunchPlan::Linux(linux) => {
                for (host, _) in cache_mounts(&linux.cache_root) {
                    std::fs::create_dir_all(host)?;
                }
                let mut args = Vec::new();
                if let Some(context) = linux.runtime.docker_context() {
                    args.push("--context".into());
                    args.push(context.into());
                }
                args.extend(docker_run_args(linux));
                let output = Command::new(&self.docker_bin)
                    .args(&args)
                    .output()
                    .map_err(|err| RunnerError::Spawn(err.to_string()))?;
                if !output.status.success() {
                    return Err(RunnerError::Spawn(
                        String::from_utf8_lossy(&output.stderr).trim().to_string(),
                    ));
                }
                let handle = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if handle.is_empty() {
                    return Err(RunnerError::Spawn(
                        "docker did not return a container id".into(),
                    ));
                }
                Ok(Spawned { handle })
            }
            LaunchPlan::Macos(macos) => {
                std::fs::create_dir_all(&macos.work_dir)?;
                let mut local = macos.clone();
                let root = macos.work_dir.parent().unwrap();
                let source = macos
                    .runner_script
                    .parent()
                    .ok_or_else(|| RunnerError::UnsafePath("runner script".into()))?;
                // Copy only the unpacked distribution, never credentials or previous jobs.
                for item in [
                    "bin",
                    "externals",
                    "run.sh",
                    "run-helper.sh.template",
                    "env.sh",
                ] {
                    let status = Command::new("cp")
                        .arg("-R")
                        .arg(source.join(item))
                        .arg(root)
                        .status()?;
                    if !status.success() {
                        return Err(RunnerError::Spawn(format!("cannot copy {item}")));
                    }
                }
                local.runner_script = root.join("bin/Runner.Listener");
                let (program, args, env) = macos_command(&local);
                let mut command = Command::new(&program);
                command
                    .arg("run")
                    .args(&args)
                    .current_dir(root)
                    .env_clear()
                    .env(
                        "PATH",
                        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
                    )
                    .env("HOME", root);
                for (key, value) in env {
                    command.env(key, value);
                }
                let child = command
                    .spawn()
                    .map_err(|err| RunnerError::Spawn(err.to_string()))?;
                Ok(Spawned {
                    handle: format!("pid:{}", child.id()),
                })
            }
        }
    }

    fn stop(&mut self, worker: &Worker, mode: StopMode) -> Result<(), RunnerError> {
        if matches!(worker.state, WorkerState::Busy | WorkerState::Draining) {
            return Err(RunnerError::RefusingToStopBusy(worker.id.clone()));
        }
        let _fence = StopFence::claim(worker)?;
        match worker.os {
            WorkerOs::Linux => {
                let action = match mode {
                    StopMode::Graceful => "stop",
                    StopMode::Kill => "kill",
                };
                let args = match mode {
                    StopMode::Graceful => vec![action, "-t", "30", worker.handle.as_str()],
                    StopMode::Kill => vec![action, worker.handle.as_str()],
                };
                let name = &worker.handle;
                let status = Command::new(&self.docker_bin)
                    .args(docker_args(worker.runtime, &args))
                    .status()
                    .map_err(|err| RunnerError::Spawn(err.to_string()))?;
                if !status.success() {
                    return Err(RunnerError::Spawn(format!(
                        "docker {action} failed for {name}"
                    )));
                }
                Ok(())
            }
            WorkerOs::Macos => {
                let Some(pid) = worker
                    .handle
                    .strip_prefix("pid:")
                    .and_then(|raw| raw.parse::<i32>().ok())
                else {
                    return Err(RunnerError::Spawn(format!(
                        "bad pid handle {}",
                        worker.handle
                    )));
                };
                let signal = match mode {
                    StopMode::Graceful => nix::sys::signal::Signal::SIGTERM,
                    StopMode::Kill => nix::sys::signal::Signal::SIGKILL,
                };
                let command = Command::new("ps")
                    .args(["-p", &pid.to_string(), "-o", "command="])
                    .output()?;
                let expected = worker
                    .work_dir
                    .with_file_name("bin")
                    .join("Runner.Listener");
                if !command.status.success()
                    || !String::from_utf8_lossy(&command.stdout)
                        .trim_start()
                        .starts_with(expected.to_string_lossy().as_ref())
                {
                    return Err(RunnerError::Spawn("runner process identity changed".into()));
                }
                if pid <= 1 {
                    return Err(RunnerError::UnsafePath("invalid pid".into()));
                }
                nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), signal)
                    .map_err(|err| RunnerError::Spawn(err.to_string()))?;
                for _ in 0..100 {
                    if !pid_alive(&worker.handle) {
                        return Ok(());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(RunnerError::Spawn("runner still exiting".into()))
            }
        }
    }

    fn wipe_work(&mut self, work_dir: &Path) -> Result<(), RunnerError> {
        assert_safe_work_dir(work_dir)?;
        if work_dir.exists() {
            std::fs::remove_dir_all(work_dir)?;
        }
        std::fs::create_dir_all(work_dir)?;
        Ok(())
    }

    fn is_alive(&self, worker: &Worker) -> bool {
        match worker.os {
            WorkerOs::Linux => {
                let name = &worker.handle;
                let output = Command::new(&self.docker_bin)
                    .args(docker_args(
                        worker.runtime,
                        &[
                            "container",
                            "ls",
                            "--all",
                            "--filter",
                            &format!("id={name}"),
                            "--format",
                            "{{.State}}",
                        ],
                    ))
                    .output();
                match output {
                    Ok(out) if out.status.success() => !matches!(
                        String::from_utf8_lossy(&out.stdout).trim(),
                        "" | "exited" | "dead"
                    ),
                    _ => true,
                }
            }
            WorkerOs::Macos => pid_alive(&worker.handle),
        }
    }
}

pub fn pid_alive(handle: &str) -> bool {
    let Some(pid) = handle
        .strip_prefix("pid:")
        .and_then(|raw| raw.parse::<i32>().ok())
    else {
        return false;
    };
    if pid <= 1 {
        return false;
    }
    let pid = nix::unistd::Pid::from_raw(pid);
    use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
    match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
        Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => false,
        _ => nix::sys::signal::kill(pid, None) != Err(nix::errno::Errno::ESRCH),
    }
}

pub fn assert_safe_work_dir(path: &Path) -> Result<(), RunnerError> {
    if !path.is_absolute() || path.file_name().and_then(|name| name.to_str()) != Some("_work") {
        return Err(RunnerError::UnsafePath(path.display().to_string()));
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(RunnerError::UnsafePath(path.display().to_string()));
    }
    Ok(())
}

fn hook_dir(work: &Path) -> PathBuf {
    work.with_file_name("hooks")
}

fn hook_env(dir: &Path) -> Vec<(String, String)> {
    [
        ("ACTIONS_RUNNER_HOOK_JOB_STARTED", "start.sh"),
        ("ACTIONS_RUNNER_HOOK_JOB_COMPLETED", "finish.sh"),
    ]
    .map(|(key, file)| (key.to_string(), dir.join(file).display().to_string()))
    .into()
}

fn install_hooks(work: &Path) -> Result<(), RunnerError> {
    use std::os::unix::fs::PermissionsExt;
    assert_safe_work_dir(work)?;
    let dir = hook_dir(work);
    std::fs::create_dir(&dir)?;
    for (file, body) in [
        (
            "start.sh",
            r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir claimed
printf '%.256s' "${GITHUB_JOB:-job}" > claimed/job
"#,
        ),
        (
            "finish.sh",
            r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
touch claimed/finished
"#,
        ),
    ] {
        let path = dir.join(file);
        std::fs::write(&path, body)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

// A single atomic mkdir arbitrates job start vs idle shutdown.
struct StopFence(PathBuf);
impl StopFence {
    fn claim(worker: &Worker) -> Result<Self, RunnerError> {
        if worker.state != WorkerState::Idle {
            return Err(RunnerError::RefusingToStopBusy(worker.id.clone()));
        }
        let path = hook_dir(&worker.work_dir).join("claimed");
        std::fs::create_dir(&path)
            .map_err(|_| RunnerError::RefusingToStopBusy(worker.id.clone()))?;
        Ok(Self(path))
    }
}
impl Drop for StopFence {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

pub fn hook_status(worker: &Worker) -> Option<(String, bool)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = hook_dir(&worker.work_dir).join("claimed");
    if !dir.exists() {
        return None;
    }
    let mut name = String::new();
    if let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(dir.join("job"))
    {
        let _ = file.take(256).read_to_string(&mut name);
    }
    Some((name, dir.join("finished").exists()))
}

pub fn cache_mounts(root: &Path) -> Vec<(PathBuf, String)> {
    [
        ("pnpm", "/home/runner/.local/share/pnpm/store"),
        ("npm", "/home/runner/.npm"),
        ("yarn", "/home/runner/.cache/yarn"),
        ("next", "/cache/next"),
        ("cargo", "/home/runner/.cargo"),
        ("go", "/home/runner/go"),
        ("pip", "/home/runner/.cache/pip"),
    ]
    .into_iter()
    .map(|(dir, guest)| (root.join(dir), guest.to_string()))
    .collect()
}

pub fn macos_cache_env(root: &Path) -> Vec<(String, String)> {
    vec![
        (
            "NPM_CONFIG_CACHE".into(),
            root.join("npm").display().to_string(),
        ),
        ("PNPM_HOME".into(), root.join("pnpm").display().to_string()),
        (
            "YARN_CACHE_FOLDER".into(),
            root.join("yarn").display().to_string(),
        ),
        (
            "NEXT_CACHE_DIR".into(),
            root.join("next").display().to_string(),
        ),
        (
            "CARGO_HOME".into(),
            root.join("cargo").display().to_string(),
        ),
        ("GOPATH".into(), root.join("go").display().to_string()),
        (
            "PIP_CACHE_DIR".into(),
            root.join("pip").display().to_string(),
        ),
        (
            "HOMEBREW_CACHE".into(),
            root.join("homebrew").display().to_string(),
        ),
        (
            "CP_HOME_DIR".into(),
            root.join("cocoapods").display().to_string(),
        ),
        (
            "DERIVED_DATA_DIR".into(),
            root.join("derived-data").display().to_string(),
        ),
        (
            "SPM_CACHE_DIR".into(),
            root.join("spm").display().to_string(),
        ),
    ]
}

pub fn docker_run_args(plan: &LinuxLaunch) -> Vec<String> {
    let mut args = vec![
        "run".into(),
        "-d".into(),
        "--rm".into(),
        "--name".into(),
        format!("minirunner-{}", plan.worker_id),
        "--platform".into(),
        plan.platform.clone(),
        "--memory".into(),
        format!("{}g", plan.memory_gb),
        "--memory-swap".into(),
        format!("{}g", plan.memory_gb),
        "-e".into(),
        format!(
            "NODE_OPTIONS=--max-old-space-size={}",
            plan.node_max_old_space_mb
        ),
        "--label".into(),
        format!("com.minirunner.runtime={}", plan.runtime.as_str()),
        "--label".into(),
        format!("com.minirunner.worker={}", plan.worker_id),
    ];
    for (host, guest) in cache_mounts(&plan.cache_root) {
        args.push("-v".into());
        args.push(format!("{}:{}", host.display(), guest));
    }
    args.push("-v".into());
    args.push(format!("{}:/home/runner/_work", plan.work_dir.display()));
    args.extend([
        "-v".into(),
        format!("{}:/opt/minirunner", hook_dir(&plan.work_dir).display()),
    ]);
    for (key, value) in hook_env(Path::new("/opt/minirunner")) {
        args.extend(["-e".into(), format!("{key}={value}")]);
    }
    args.push(plan.image.clone());
    args.push("./run.sh".into());
    args.push("--jitconfig".into());
    args.push(plan.jit_config.clone());
    args
}

pub fn redacted_docker_args(plan: &LinuxLaunch) -> Vec<String> {
    let mut args = docker_run_args(plan);
    if let Some(index) = args.iter().position(|arg| arg == "--jitconfig") {
        if let Some(value) = args.get_mut(index + 1) {
            *value = "***".into();
        }
    }
    args
}

pub fn macos_command(plan: &MacosLaunch) -> (String, Vec<String>, Vec<(String, String)>) {
    let mut env = macos_cache_env(&plan.cache_root);
    env.extend(hook_env(&hook_dir(&plan.work_dir)));
    env.push(("RUNNER_WORKDIR".into(), plan.work_dir.display().to_string()));
    env.push((
        "NODE_OPTIONS".into(),
        format!("--max-old-space-size={}", plan.node_max_old_space_mb),
    ));
    (
        plan.runner_script.display().to_string(),
        vec!["--jitconfig".into(), plan.jit_config.clone()],
        env,
    )
}

pub fn parse_docker_mem_mib(text: &str) -> Option<u64> {
    let used = text.split('/').next()?.trim();
    let split_at = used.find(|ch: char| ch.is_ascii_alphabetic())?;
    let number: f64 = used[..split_at].trim().parse().ok()?;
    let unit = used[split_at..].trim().to_ascii_lowercase();
    let mib = match unit.as_str() {
        "b" => number / 1024.0 / 1024.0,
        "kib" | "kb" => number / 1024.0,
        "mib" | "mb" => number,
        "gib" | "gb" => number * 1024.0,
        _ => return None,
    };
    Some(mib.round() as u64)
}

pub fn plan_fleet(workers: &[Worker], goal: &FleetGoal) -> FleetPlan {
    let mut idle: Vec<&Worker> = workers
        .iter()
        .filter(|worker| worker.state == WorkerState::Idle)
        .collect();
    idle.sort_by_key(|worker| worker.started_unix);
    let busy: Vec<&Worker> = workers
        .iter()
        .filter(|worker| matches!(worker.state, WorkerState::Busy | WorkerState::Draining))
        .collect();

    if !goal.accept_jobs {
        return FleetPlan {
            spawn_os: Vec::new(),
            stop_ids: idle.iter().map(|worker| worker.id.clone()).collect(),
            mark_draining: busy
                .iter()
                .filter(|worker| worker.state == WorkerState::Busy)
                .map(|worker| worker.id.clone())
                .collect(),
        };
    }

    let pending = workers
        .iter()
        .filter(|w| w.state == WorkerState::Pending)
        .count() as u32;
    let max_concurrent = goal.max_concurrent;
    let max_idle = goal.max_idle.min(max_concurrent);
    let min_idle = goal.min_idle.min(max_idle);
    let busy_count = busy.len() as u32;
    let mut kept: Vec<String> = idle.iter().map(|worker| worker.id.clone()).collect();
    let mut stop_ids = Vec::new();

    while busy_count + kept.len() as u32 > max_concurrent && !kept.is_empty() {
        stop_ids.push(kept.remove(0));
    }
    while kept.len() as u32 > max_idle && !kept.is_empty() {
        stop_ids.push(kept.remove(0));
    }

    let mut spawn_os = Vec::new();
    let mut projected_idle = kept.len() as u32 + pending;
    let mut projected_total = busy_count + projected_idle;
    while projected_idle < min_idle && projected_total < max_concurrent {
        spawn_os.push(choose_os(workers, &spawn_os, goal.os_mode));
        projected_idle += 1;
        projected_total += 1;
    }

    FleetPlan {
        spawn_os,
        stop_ids,
        mark_draining: Vec::new(),
    }
}

fn choose_os(workers: &[Worker], pending: &[WorkerOs], mode: OsMode) -> WorkerOs {
    match mode {
        OsMode::Linux => WorkerOs::Linux,
        OsMode::Macos => WorkerOs::Macos,
        OsMode::Both => {
            let mut linux = 0;
            let mut macos = 0;
            for worker in workers {
                if worker.state == WorkerState::Exited {
                    continue;
                }
                match worker.os {
                    WorkerOs::Linux => linux += 1,
                    WorkerOs::Macos => macos += 1,
                }
            }
            for os in pending {
                match os {
                    WorkerOs::Linux => linux += 1,
                    WorkerOs::Macos => macos += 1,
                }
            }
            if linux <= macos {
                WorkerOs::Linux
            } else {
                WorkerOs::Macos
            }
        }
    }
}

pub fn runner_labels(local: &str, os: WorkerOs) -> Vec<String> {
    let mut labels = vec![local.to_string(), "self-hosted".into(), "ARM64".into()];
    labels.push(match os {
        WorkerOs::Linux => "Linux".into(),
        WorkerOs::Macos => "macOS".into(),
    });
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(id: &str, state: WorkerState, os: WorkerOs, started: u64) -> Worker {
        Worker {
            registration: None,
            id: id.into(),
            os,
            state,
            memory_limit_mb: 6144,
            memory_used_mb: 0,
            work_dir: PathBuf::from(format!("/tmp/minirunner/{id}/_work")),
            job_name: None,
            started_unix: started,
            job_started_unix: None,
            handle: format!("mock-{id}"),
            restart_when_done: false,
            runtime: LinuxRuntime::Colima,
        }
    }

    fn goal(accept: bool) -> FleetGoal {
        FleetGoal {
            accept_jobs: accept,
            max_concurrent: 2,
            min_idle: 1,
            max_idle: 2,
            os_mode: OsMode::Linux,
        }
    }

    #[test]
    fn fleet_keeps_a_warm_idle_slot_and_drain_never_lists_busy_workers() {
        let plan = plan_fleet(&[], &goal(true));
        assert_eq!(plan.spawn_os, vec![WorkerOs::Linux]);

        let workers = vec![
            worker("busy", WorkerState::Busy, WorkerOs::Linux, 1),
            worker("idle", WorkerState::Idle, WorkerOs::Linux, 2),
        ];
        let plan = plan_fleet(&workers, &goal(true));
        assert!(plan.spawn_os.is_empty());
        assert!(plan.stop_ids.is_empty());

        let plan = plan_fleet(&workers, &goal(false));
        assert_eq!(plan.stop_ids, vec!["idle".to_string()]);
        assert_eq!(plan.mark_draining, vec!["busy".to_string()]);
        assert!(plan.spawn_os.is_empty());
    }

    #[test]
    fn both_os_mode_alternates_and_user_cap_limits_spawns() {
        let mut goal = goal(true);
        goal.os_mode = OsMode::Both;
        goal.min_idle = 2;
        goal.max_idle = 2;
        let plan = plan_fleet(&[], &goal);
        assert_eq!(plan.spawn_os, vec![WorkerOs::Linux, WorkerOs::Macos]);

        goal.max_concurrent = 1;
        goal.min_idle = 2;
        goal.max_idle = 2;
        let plan = plan_fleet(&[], &goal);
        assert_eq!(plan.spawn_os, vec![WorkerOs::Linux]);
    }

    #[test]
    fn docker_and_macos_commands_carry_limits_mounts_and_jit() {
        let linux = LinuxLaunch {
            worker_id: "w1".into(),
            runtime: LinuxRuntime::Colima,
            image: DEFAULT_RUNNER_IMAGE.into(),
            memory_gb: 6,
            node_max_old_space_mb: 4096,
            platform: "linux/arm64".into(),
            cache_root: PathBuf::from("/cache"),
            work_dir: PathBuf::from("/work/w1/_work"),
            jit_config: "encoded-jit".into(),
            labels: vec!["minirunner-linux".into()],
        };
        let args = docker_run_args(&linux);
        assert!(args.contains(&"--rm".into()));
        assert!(args.contains(&"--memory".into()));
        assert!(args.contains(&"6g".into()));
        assert!(args.contains(&"NODE_OPTIONS=--max-old-space-size=4096".into()));
        assert!(args.contains(&"com.minirunner.runtime=colima".into()));
        assert!(args.iter().any(|arg| arg.contains("/cache/pnpm:")));
        assert!(args.contains(&"--jitconfig".into()));
        assert!(!args.iter().any(|arg| arg == "--token"));
        let redacted = redacted_docker_args(&linux);
        assert!(redacted.contains(&"***".into()));
        assert!(!redacted.iter().any(|arg| arg == "encoded-jit"));

        let macos = MacosLaunch {
            worker_id: "m1".into(),
            runner_script: PathBuf::from("/opt/runner/run.sh"),
            work_dir: PathBuf::from("/work/m1/_work"),
            jit_config: "encoded-jit".into(),
            node_max_old_space_mb: 4096,
            cache_root: PathBuf::from("/cache"),
            labels: vec!["minirunner-macos".into()],
        };
        let (program, args, env) = macos_command(&macos);
        assert_eq!(program, "/opt/runner/run.sh");
        assert_eq!(args[0], "--jitconfig");
        assert!(env
            .iter()
            .any(|(key, value)| key == "NODE_OPTIONS" && value.contains("4096")));
        assert!(env
            .iter()
            .any(|(key, value)| key == "CARGO_HOME" && value.ends_with("/cache/cargo")));
        assert!(env.iter().any(|(key, _)| key == "DERIVED_DATA_DIR"));
    }

    #[test]
    fn hook_arbitrates_stop_and_preserves_finished_job_until_exit() {
        let temp = tempfile::tempdir().unwrap();
        let mut w = worker("w1", WorkerState::Idle, WorkerOs::Linux, 1);
        w.work_dir = temp.path().join("_work");
        install_hooks(&w.work_dir).unwrap();
        let run = |script: &str| {
            Command::new(hook_dir(&w.work_dir).join(script))
                .env("GITHUB_JOB", "build")
                .output()
                .unwrap()
                .status
                .success()
        };
        let guard = StopFence::claim(&w).unwrap();
        assert!(!run("start.sh"));
        drop(guard);
        assert!(run("start.sh"));
        assert!(StopFence::claim(&w).is_err());
        assert_eq!(hook_status(&w), Some(("build".into(), false)));
        assert!(run("finish.sh"));
        assert_eq!(hook_status(&w), Some(("build".into(), true)));
        assert!(StopFence::claim(&w).is_err());
    }

    #[test]
    #[ignore = "requires Docker Desktop and the official runner image"]
    fn docker_mounts_and_hooks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut w = worker("smoke", WorkerState::Idle, WorkerOs::Linux, 1);
        w.work_dir = root.join("_work");
        std::fs::create_dir(&w.work_dir).unwrap();
        install_hooks(&w.work_dir).unwrap();
        for (host, _) in cache_mounts(&root) {
            std::fs::create_dir_all(host).unwrap();
        }
        let plan = LinuxLaunch {
            worker_id: format!("smoke-{}", std::process::id()),
            runtime: LinuxRuntime::Docker,
            image: DEFAULT_RUNNER_IMAGE.into(),
            memory_gb: 1,
            node_max_old_space_mb: 512,
            platform: "linux/arm64".into(),
            cache_root: root.clone(),
            work_dir: w.work_dir.clone(),
            jit_config: String::new(),
            labels: vec![],
        };
        let mut args = docker_run_args(&plan);
        args.truncate(args.len() - 3);
        args[1] = "--network=none".into();
        let out = Command::new(resolve_tool("docker"))
            .args(args)
            .args([
                "sh",
                "-ec",
                r#"test -x ./run.sh
test "$HOME" = /home/runner
touch _work/result "$HOME/.npm/cache"
GITHUB_JOB=smoke "$ACTIONS_RUNNER_HOOK_JOB_STARTED"
"$ACTIONS_RUNNER_HOOK_JOB_COMPLETED""#,
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(root.join("npm/cache").is_file());
        assert!(w.work_dir.join("result").is_file());
        assert_eq!(hook_status(&w), Some(("smoke".into(), true)));
    }

    #[test]
    fn wipe_guard_and_mock_spawner_refuse_unsafe_or_busy_stops() {
        assert!(assert_safe_work_dir(Path::new("_work")).is_err());
        assert!(assert_safe_work_dir(Path::new("/tmp/minirunner/cache")).is_err());
        assert!(assert_safe_work_dir(Path::new("/tmp/minirunner/w1/_work")).is_ok());

        let mut spawner = MockSpawner::default();
        let mut busy = worker("busy", WorkerState::Busy, WorkerOs::Linux, 1);
        busy.work_dir = PathBuf::from("/tmp/minirunner/busy/_work");
        assert!(matches!(
            spawner.stop(&busy, StopMode::Kill),
            Err(RunnerError::RefusingToStopBusy(_))
        ));
        assert!(parse_docker_mem_mib("123.4MiB / 6GiB") == Some(123));
        assert_eq!(parse_docker_mem_mib("1.5GiB / 6GiB"), Some(1536));
    }

    #[test]
    fn docker_runtime_label_differs_from_colima() {
        let mut linux = LinuxLaunch {
            worker_id: "w1".into(),
            runtime: LinuxRuntime::Docker,
            image: DEFAULT_RUNNER_IMAGE.into(),
            memory_gb: 6,
            node_max_old_space_mb: 4096,
            platform: "linux/arm64".into(),
            cache_root: PathBuf::from("/cache"),
            work_dir: PathBuf::from("/work/w1/_work"),
            jit_config: "x".into(),
            labels: vec![],
        };
        assert!(docker_run_args(&linux).contains(&"com.minirunner.runtime=docker".into()));
        linux.runtime = LinuxRuntime::Colima;
        assert!(docker_run_args(&linux).contains(&"com.minirunner.runtime=colima".into()));
    }
}
