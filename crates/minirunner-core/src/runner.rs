//! Runner fleet planning and command builders.
//!
//! Automatic mode requests JIT registrations. Fixed mode restarts persistent
//! listeners from read-only identity volumes. Both use disposable work directories
//! for each listener lifetime. A busy listener must finish before shutdown.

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
    Fixed {
        linux: LinuxLaunch,
        identity: crate::fixed::Identity,
        storage_id: String,
        repositories: Vec<crate::fixed::RepositoryRef>,
    },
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
    #[serde(default)]
    pub organization: bool,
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

// Finder and launchd usually supply only system paths. Keep the same search
// order for Docker itself and the helper programs it spawns on the host.
fn tool_dirs(path: &std::ffi::OsStr, home: Option<PathBuf>, docker: bool) -> Vec<PathBuf> {
    let mut dirs = std::env::split_paths(path)
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    if docker {
        if let Some(home) = home.filter(|dir| dir.is_absolute()) {
            dirs.push(home.join(".docker/bin"));
            dirs.push(home.join(".orbstack/bin"));
            dirs.push(home.join("Applications/OrbStack.app/Contents/MacOS/xbin"));
            dirs.push(home.join("Applications/Docker.app/Contents/Resources/bin"));
        }
        dirs.push("/Applications/Docker.app/Contents/Resources/bin".into());
        dirs.push("/Applications/OrbStack.app/Contents/MacOS/xbin".into());
    }
    dirs.retain(|dir| std::env::join_paths([dir]).is_ok());
    dirs
}

fn search_dirs(docker: bool) -> Vec<PathBuf> {
    tool_dirs(
        &std::env::var_os("PATH").unwrap_or_default(),
        std::env::var_os("HOME").map(PathBuf::from),
        docker,
    )
}

fn executable(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    dirs.iter().map(|dir| dir.join(name)).find(|file| {
        file.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

pub fn resolve_tool(name: &str) -> String {
    executable(&search_dirs(name == "docker"), name)
        .map_or_else(|| name.into(), |file| file.display().to_string())
}

pub fn docker_helper_available(name: &str) -> bool {
    executable(&search_dirs(true), name).is_some()
}

fn docker_with_dirs(program: &str, dirs: &[PathBuf]) -> Command {
    let mut command = Command::new(program);
    command.env(
        "PATH",
        std::env::join_paths(dirs).expect("validated search directories"),
    );
    command
}

pub fn docker_command(program: &str) -> Command {
    docker_with_dirs(program, &search_dirs(true))
}

// Read stdout concurrently so a long container list cannot fill the pipe.
// Only the short-lived diagnostic client is terminated on timeout.
pub fn read_tool(command: &mut Command, seconds: u64) -> Option<String> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || std::io::read_to_string(stdout));
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    reader.join().ok()?.ok()
                } else {
                    None
                }
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

pub fn docker_args(runtime: LinuxRuntime, args: &[&str]) -> Vec<String> {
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
            LaunchPlan::Linux(l) | LaunchPlan::Fixed { linux: l, .. } => &l.work_dir,
            LaunchPlan::Macos(m) => &m.work_dir,
        };
        if let LaunchPlan::Fixed { repositories, .. } = plan {
            install_fixed_hooks(dir, repositories)?;
        } else {
            install_hooks(dir)?;
        }
        match plan {
            LaunchPlan::Linux(linux) | LaunchPlan::Fixed { linux, .. } => {
                for (host, _) in cache_mounts(&linux.cache_root) {
                    std::fs::create_dir_all(host)?;
                }
                let mut args = Vec::new();
                if let Some(context) = linux.runtime.docker_context() {
                    args.push("--context".into());
                    args.push(context.into());
                }
                if let LaunchPlan::Fixed {
                    identity,
                    storage_id,
                    ..
                } = plan
                {
                    let label =
                        format!(r#"{{{{index .Labels "{}"}}}}"#, crate::fixed::VOLUME_LABEL);
                    let check = read_tool(
                        docker_command(&self.docker_bin).args(&args).args([
                            "volume",
                            "inspect",
                            "--format",
                            &label,
                            &identity.volume(),
                        ]),
                        5,
                    );
                    if !identity.valid() || check.is_none_or(|label| label.trim() != storage_id) {
                        return Err(RunnerError::Spawn(
                            "Missing fixed runner volume. Check Docker and reopen setup.".into(),
                        ));
                    }
                    args.extend(fixed_run_args(linux, identity));
                    let handle = read_tool(docker_command(&self.docker_bin).args(args), 120)
                        .map(|output| output.trim().to_owned())
                        .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                        .ok_or_else(|| {
                            RunnerError::Spawn(
                                "Could not start a fixed listener. Check Docker and file sharing."
                                    .into(),
                            )
                        })?;
                    return Ok(Spawned { handle });
                }
                args.extend(docker_run_args(linux));
                let output = docker_command(&self.docker_bin)
                    .args(&args)
                    .output()
                    .map_err(|err| RunnerError::Spawn(err.to_string()))?;
                if !output.status.success() {
                    let error = String::from_utf8_lossy(&output.stderr);
                    if error.contains("bind source path does not exist")
                        || error.contains("Mounts denied")
                    {
                        return Err(RunnerError::Spawn(format!(
                            "Share the work and cache directories with {} as writable mounts. {}",
                            linux.runtime.as_str(),
                            error.trim()
                        )));
                    }
                    return Err(RunnerError::Spawn(error.trim().to_string()));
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
                if read_tool(
                    docker_command(&self.docker_bin).args(docker_args(worker.runtime, &args)),
                    40,
                )
                .is_none()
                {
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
                let output = read_tool(
                    docker_command(&self.docker_bin).args(docker_args(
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
                    )),
                    5,
                );
                // Losing contact with Docker is not evidence of a stopped job.
                output.is_none_or(|state| !matches!(state.trim(), "" | "exited" | "dead"))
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

// A persistent listener must relinquish the claim for every subsequent job.
// The completion hook runs just before the listener reports its result.
fn install_fixed_hooks(
    work: &Path,
    approved: &[crate::fixed::RepositoryRef],
) -> Result<(), RunnerError> {
    install_hooks(work)?;
    let mut allowed = String::new();
    for r in approved {
        if r.id == 0 || crate::fixed::repository(&r.name).as_ref() != Ok(&r.name) {
            return Err(RunnerError::Spawn(
                "Invalid repository in the fixed runner allowlist.".into(),
            ));
        }
        allowed.push_str(&format!("{} {}\n", r.id, r.name));
    }
    std::fs::write(hook_dir(work).join("approved"), allowed)?;
    std::fs::write(
        hook_dir(work).join("start.sh"),
        r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir claimed
if [ -d suspended ]; then
  rmdir claimed
  echo "MiniRunner stopped accepting jobs. Check GitHub access and resume before retrying." >&2
  exit 1
fi
if ! grep -Fixq -- "${GITHUB_REPOSITORY_ID:-} ${GITHUB_REPOSITORY:-}" approved; then
  rmdir claimed
  echo "MiniRunner did not approve this repository. Review the connection." >&2
  exit 1
fi
printf '%.160s' "$GITHUB_REPOSITORY" > claimed/repository
printf '%.256s' "${GITHUB_JOB:-job}" > claimed/job
"#,
    )?;
    std::fs::write(
        hook_dir(work).join("finish.sh"),
        r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
test -f claimed/job || exit 0
touch completed
rm -f claimed/job claimed/repository
rmdir claimed
"#,
    )?;
    Ok(())
}

// A persistent listener can be assigned another job between the completion
// hook and docker stop. Refuse the new start before any workflow steps run.
pub(crate) fn suspend_fixed(worker: &Worker, suspend: bool) -> std::io::Result<()> {
    let marker = hook_dir(&worker.work_dir).join("suspended");
    if suspend {
        match std::fs::create_dir(&marker) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && marker.is_dir() => Ok(()),
            result => result,
        }
    } else {
        match std::fs::remove_dir(marker) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

pub(crate) fn completing(worker: &Worker) -> bool {
    hook_dir(&worker.work_dir)
        .join("completed")
        .metadata()
        .and_then(|info| info.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age.as_secs() < 8)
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

fn claim_field(path: &Path) -> String {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut value = String::new();
    if let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
    {
        let _ = file.take(256).read_to_string(&mut value);
    }
    value
}

pub(crate) fn claimed_repository(worker: &Worker) -> String {
    claim_field(&hook_dir(&worker.work_dir).join("claimed/repository"))
}

pub fn hook_status(worker: &Worker) -> Option<(String, bool)> {
    let dir = hook_dir(&worker.work_dir).join("claimed");
    dir.exists()
        .then(|| (claim_field(&dir.join("job")), dir.join("finished").exists()))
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

fn listener_args(plan: &LinuxLaunch, name: &str) -> Vec<String> {
    let mut args = vec![
        "run".into(),
        "-d".into(),
        "--rm".into(),
        "--name".into(),
        format!("minirunner-{name}"),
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
    // All sources were created on the Mac. A missing source inside the VM must
    // fail the launch. With -v Docker silently created a root-owned VM directory.
    let mut mounts = cache_mounts(&plan.cache_root);
    mounts.push((plan.work_dir.clone(), "/home/runner/_work".into()));
    mounts.push((hook_dir(&plan.work_dir), "/opt/minirunner".into()));
    for (host, guest) in mounts {
        // Docker parses --mount as CSV, including for paths with commas or quotes.
        let source = host.display().to_string().replace('"', "\"\"");
        args.push("--mount".into());
        args.push(format!("type=bind,\"source={source}\",target={guest}"));
    }
    for (key, value) in hook_env(Path::new("/opt/minirunner")) {
        args.extend(["-e".into(), format!("{key}={value}")]);
    }
    args
}

pub(crate) const FIXED_START: &str = r#"
umask 077
cp /identity/.runner /identity/.credentials /identity/.credentials_rsaparams .
export RUNNER_MANUALLY_TRAP_SIG=1
exec ./run.sh
"#;

fn fixed_run_args(plan: &LinuxLaunch, identity: &crate::fixed::Identity) -> Vec<String> {
    // The Docker name is stable even if two supervisors try to launch the same identity.
    let mut args = listener_args(plan, &identity.name());
    args.extend([
        "--mount".into(),
        format!(
            "type=volume,source={},target=/identity,readonly",
            identity.volume()
        ),
        "--entrypoint".into(),
        "/bin/bash".into(),
        plan.image.clone(),
        "-euc".into(),
        FIXED_START.into(),
    ]);
    args
}

pub fn docker_run_args(plan: &LinuxLaunch) -> Vec<String> {
    let mut args = listener_args(plan, &plan.worker_id);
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
#[path = "../tests/support/recovery.rs"]
mod recovery;

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
pub(crate) mod smoke;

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
    fn gui_and_docker_share_the_helper_search_path() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".docker/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let helper = bin.join("docker-credential-fake");
        std::fs::write(&helper, "fixture").unwrap();
        let dirs = tool_dirs(
            "/usr/bin:/bin:.".as_ref(),
            Some(home.path().to_owned()),
            true,
        );
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        assert!(dirs.contains(&home.path().join(".orbstack/bin")));
        assert!(dirs.contains(
            &home
                .path()
                .join("Applications/OrbStack.app/Contents/MacOS/xbin")
        ));
        assert!(dirs.contains(&PathBuf::from(
            "/Applications/OrbStack.app/Contents/MacOS/xbin"
        )));
        assert!(!dirs.contains(&PathBuf::from(".")));
        assert!(executable(&dirs, "docker-credential-fake").is_none());
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            executable(&dirs, "docker-credential-fake"),
            Some(helper.clone())
        );
        // Resolve, never run, the dummy helper in an isolated mock child.
        let out = docker_with_dirs("/bin/sh", &dirs)
            .args(["-c", "command -v docker-credential-fake"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            helper.to_str().unwrap()
        );
        let dirs = tool_dirs("/custom/bin:/usr/bin".as_ref(), None, true);
        assert_eq!(dirs[0], Path::new("/custom/bin"));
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
        assert_eq!(args.iter().filter(|arg| *arg == "--mount").count(), 9);
        assert!(!args.iter().any(|arg| arg == "-v"));
        assert!(args.iter().any(|arg| arg.contains("source=/cache/pnpm\"")));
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
    fn fixed_hooks_are_repeatable_and_share_the_idle_shutdown_fence() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = worker("w1", WorkerState::Idle, WorkerOs::Linux, 1);
        w.work_dir = tmp.path().join("_work");
        install_fixed_hooks(
            &w.work_dir,
            &[crate::fixed::RepositoryRef {
                id: 11,
                name: "acme/web".into(),
            }],
        )
        .unwrap();
        let run = |file: &str, job: &str| {
            Command::new(hook_dir(&w.work_dir).join(file))
                .env(
                    "GITHUB_REPOSITORY_ID",
                    if job == "recreated" { "99" } else { "11" },
                )
                .env(
                    "GITHUB_REPOSITORY",
                    if job == "foreign" {
                        "other/web"
                    } else {
                        "Acme/Web"
                    },
                )
                .env("GITHUB_JOB", job)
                .output()
                .unwrap()
                .status
                .success()
        };
        suspend_fixed(&w, true).unwrap();
        assert!(!run("start.sh", "suspended"));
        assert!(hook_status(&w).is_none());
        suspend_fixed(&w, false).unwrap();
        for rejected in ["recreated", "foreign"] {
            assert!(!run("start.sh", rejected));
            assert!(hook_status(&w).is_none());
        }
        for job in ["build", "test", "lint"] {
            assert!(run("start.sh", job));
            assert_eq!(hook_status(&w), Some((job.into(), false)));
            assert!(StopFence::claim(&w).is_err());
            assert!(run("finish.sh", job));
            assert!(hook_status(&w).is_none() && completing(&w));
            let _fence = StopFence::claim(&w).unwrap();
            assert!(!run("start.sh", "blocked"));
        }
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
    #[ignore = "requires Colima, OrbStack or Docker Desktop and the official runner image"]
    fn docker_mounts_and_hooks() {
        let (runtime, temp) = smoke::environment();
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
            runtime,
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
        // An unavailable source must stop the launch, never create a new
        // VM-only directory that hides the actual workspace from the host.
        let missing = root.join("missing");
        let mut invalid = args.clone();
        let work_mount = invalid
            .iter_mut()
            .find(|arg| arg.ends_with("target=/home/runner/_work"))
            .unwrap();
        *work_mount = work_mount.replace(w.work_dir.to_str().unwrap(), missing.to_str().unwrap());
        let rejected = docker_command(&resolve_tool("docker"))
            .args(docker_args(runtime, &[]))
            .args(invalid)
            .arg("true")
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(!missing.exists());
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            error.contains("bind source path does not exist") || error.contains("Mounts denied"),
            "{error}"
        );
        let out = docker_command(&resolve_tool("docker"))
            .args(docker_args(runtime, &[]))
            .args(args)
            .args([
                "sh",
                "-ec",
                r#"test -x ./run.sh
test "$HOME" = /home/runner
test "$(id -un)" = runner
touch _work/result
for path in "$HOME/.local/share/pnpm/store" "$HOME/.npm" "$HOME/.cache/yarn" /cache/next "$HOME/.cargo" "$HOME/go" "$HOME/.cache/pip"; do
    touch "$path/cache"
done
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
        for (host, _) in cache_mounts(&root) {
            assert!(host.join("cache").is_file(), "{}", host.display());
        }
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
        linux.runtime = LinuxRuntime::OrbStack;
        assert!(docker_run_args(&linux).contains(&"com.minirunner.runtime=orbstack".into()));
        linux.runtime = LinuxRuntime::Colima;
        assert!(docker_run_args(&linux).contains(&"com.minirunner.runtime=colima".into()));
    }
}
