use minirunner_core::config::LinuxRuntime;
use std::path::{Path, PathBuf};
use std::process::Command;

use minirunner_core::connect::{
    assess_environment, colima_vm_size, EnvironmentProbe, EnvironmentReport, Readiness,
    RuntimeStatus, Runtimes,
};
use minirunner_core::monitor::{disk_usage_gb, memory_reading};
use minirunner_core::runner::{docker_args, docker_command, docker_helper_available, resolve_tool};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ColimaSetupResult {
    pub ok: bool,
    pub detail: String,
    pub log: String,
    pub environment: EnvironmentReport,
}

pub fn collect_environment(root: PathBuf) -> EnvironmentReport {
    let (os_name, os_version) = host_os();
    let (disk_free_gb, disk_total_gb) = disk_usage_gb(&root).unwrap_or((0.0, 0.0));
    let memory = memory_reading();
    let runtimes = probe_runtimes(desktop_installed(), orbstack_installed(), tool_output);
    assess_environment(&EnvironmentProbe {
        os_name,
        os_version,
        ram_gb: memory.total_gb,
        available_ram_gb: memory.available_gb,
        disk_free_gb,
        disk_total_gb,
        runtimes,
    })
}

pub(crate) fn engine_reachable(runtime: LinuxRuntime) -> bool {
    runtime.docker_context().is_some_and(|context| {
        command_succeeds(
            &resolve_tool("docker"),
            &[
                "--context",
                context,
                "info",
                "--format",
                "{{.ServerVersion}}",
            ],
        )
    })
}

fn application_location(path: &Path) -> bool {
    path.is_absolute()
        && !path.components().any(|component| {
            let part = component.as_os_str().to_string_lossy();
            matches!(
                part.as_ref(),
                ".Trash" | ".Trashes" | "com.docker.install" | ".."
            ) || part.starts_with(".Trash-")
        })
}

pub(crate) fn installed_app(name: &str, executable: &str, query: &str) -> bool {
    let valid = |bundle: &Path| {
        // Spotlight can return trashed apps. Reject those paths before any file access.
        application_location(bundle)
            && bundle.canonicalize().is_ok_and(|resolved| {
                application_location(&resolved)
                    && resolved.join("Contents/Info.plist").is_file()
                    && resolved.join("Contents/MacOS").join(executable).is_file()
            })
    };
    if valid(&Path::new("/Applications").join(name))
        || std::env::var_os("HOME")
            .is_some_and(|home| valid(&PathBuf::from(home).join("Applications").join(name)))
    {
        return true;
    }
    let mut search = Command::new("mdfind");
    search.arg(query);
    read_command(search).is_some_and(|paths| paths.lines().any(|path| valid(Path::new(path))))
}

const ORBSTACK_ID: &str = "dev.kdrag0n.MacVirt";

fn orbstack_installed() -> bool {
    installed_app(
        "OrbStack.app",
        "OrbStack",
        &format!(r#"kMDItemCFBundleIdentifier == "{ORBSTACK_ID}""#),
    )
}

fn desktop_installed() -> bool {
    installed_app(
        "Docker.app",
        "com.docker.backend",
        r#"kMDItemCFBundleIdentifier == "com.docker.docker""#,
    )
}

// A dead VM can leave its host agent behind. In that state status fails
// and another start is a no-op. Distinguish it from a stopped instance.
fn listed_running(list: &str) -> bool {
    list.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .any(|p| p["name"] == "default" && p["status"] == "Running")
}

pub const COLIMA_RECOVERY: &str =
    "colima stop && colima start --activate=false && docker --context colima info";

pub const ORBSTACK_RECOVERY: &str = "orb restart docker && docker --context orbstack info";

fn probe_runtimes(
    desktop_installed: bool,
    orbstack_installed: bool,
    output: impl Fn(&str, &[&str]) -> Option<String>,
) -> Runtimes {
    let docker = resolve_tool("docker");
    let colima = resolve_tool("colima");
    let docker_cli = output(&docker, &["--version"]).is_some();
    let engine = |runtime: LinuxRuntime, installed: bool, running: bool| {
        let stats = if docker_cli && installed {
            output(
                &docker,
                &[
                    "--context",
                    runtime.docker_context().unwrap(),
                    "info",
                    "--format",
                    "{{.MemTotal}}",
                ],
            )
        } else {
            None
        };
        RuntimeStatus {
            installed,
            running: running || stats.is_some(),
            reachable: stats.is_some(),
            vm_memory_bytes: stats
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n > 0),
        }
    };
    let colima_installed = output(&colima, &["version"]).is_some();
    let colima_running = colima_installed
        && (output(&colima, &["status"]).is_some()
            || output(&colima, &["list", "--json"]).is_some_and(|list| listed_running(&list)));
    let colima = if colima_running {
        engine(LinuxRuntime::Colima, true, true)
    } else {
        RuntimeStatus {
            installed: colima_installed,
            ..Default::default()
        }
    };
    // A GUI can be open before its Docker socket responds. Never start an app
    // or change the current Docker context just to check its status.
    let app = |runtime, installed, process: &str| {
        let mut status = engine(runtime, installed, false);
        if installed && !status.reachable {
            status.running = output("pgrep", &["-x", process]).is_some();
        }
        status
    };
    Runtimes {
        docker_cli,
        desktop: app(
            LinuxRuntime::Docker,
            desktop_installed,
            "com.docker.backend",
        ),
        orbstack: app(LinuxRuntime::OrbStack, orbstack_installed, "OrbStack"),
        colima,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub status: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ListError {
    NonLocal,
    Unreachable,
    InvalidOutput,
}

fn list_args(runtime: LinuxRuntime) -> Vec<String> {
    docker_args(
        runtime,
        &["ps", "--format", "{{.Names}}\t{{.Image}}\t{{.Status}}"],
    )
}

pub fn running_containers(runtime: LinuxRuntime) -> Result<Vec<Container>, ListError> {
    let docker = resolve_tool("docker");
    list_local(runtime, |args| {
        let mut command = docker_command(&docker);
        command.args(args);
        read_command(command)
    })
}

fn list_local(
    runtime: LinuxRuntime,
    run: impl Fn(&[String]) -> Option<String>,
) -> Result<Vec<Container>, ListError> {
    let context = runtime.docker_context().ok_or(ListError::Unreachable)?;
    let inspect = [
        "context",
        "inspect",
        context,
        "--format",
        "{{.Endpoints.docker.Host}}",
    ]
    .map(String::from);
    let endpoint = run(&inspect).ok_or(ListError::Unreachable)?;
    if !endpoint.trim().starts_with("unix:///") {
        return Err(ListError::NonLocal);
    }
    let output = run(&list_args(runtime)).ok_or(ListError::Unreachable)?;
    parse_containers(&output)
}

fn parse_containers(output: &str) -> Result<Vec<Container>, ListError> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.splitn(3, '\t');
            let mut field = || {
                fields
                    .next()
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .ok_or(ListError::InvalidOutput)
            };
            Ok(Container {
                name: field()?,
                image: field()?,
                status: field()?,
            })
        })
        .collect()
}

pub fn install_colima(root: PathBuf) -> Result<ColimaSetupResult, String> {
    prepare_colima(root, true)
}

/// Only used by the explicit CLI install command or after setup confirmation.
/// The CLI executes the same allowlisted Homebrew commands shown in Rune.
pub fn install_app(runtime: LinuxRuntime, root: PathBuf) -> Result<(), String> {
    use crate::tools::Package;
    if !cfg!(target_os = "macos") {
        return Err("App installation requires macOS.".into());
    }
    let (installed, package) = match runtime {
        LinuxRuntime::OrbStack => (orbstack_installed(), Package::OrbStack),
        LinuxRuntime::Docker => (desktop_installed(), Package::Desktop),
        LinuxRuntime::Colima => return Err("Use the Colima installer.".into()),
    };
    if !installed {
        let brew = resolve_tool("brew");
        let result = Command::new(&brew)
            .args(package.command().split_ascii_whitespace().skip(1))
            .env("PATH", tool_path())
            .status()
            .map_err(|_| {
                format!(
                    "Install Homebrew or download {} from {}.",
                    package.name(),
                    package.source()
                )
            })?;
        if !result.success() {
            return Err(format!("Homebrew could not install {}.", package.name()));
        }
    } else if engine_reachable(runtime) {
        return Ok(());
    }
    start_runtime(runtime, root)
}

/// Starting an installed engine must never silently install tools, even when
/// the environment changes between probing and clicking Start.
pub fn start_runtime(runtime: LinuxRuntime, root: PathBuf) -> Result<(), String> {
    match runtime {
        LinuxRuntime::Colima => {
            let setup = prepare_colima(root, false)?;
            if setup.ok {
                Ok(())
            } else {
                Err(setup.detail)
            }
        }
        LinuxRuntime::OrbStack => open_engine(runtime, ORBSTACK_ID),
        LinuxRuntime::Docker => open_engine(runtime, "com.docker.docker"),
    }
}

fn open_engine(runtime: LinuxRuntime, bundle: &str) -> Result<(), String> {
    let name = runtime.display_name();
    if !Command::new("/usr/bin/open")
        .args(["-b", bundle])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err(format!("Open {name} and recheck the engine."));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        if engine_reachable(runtime) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Err(format!(
        "{name} is still starting. Recheck when the engine is ready."
    ))
}

fn prepare_colima(root: PathBuf, install: bool) -> Result<ColimaSetupResult, String> {
    if !cfg!(target_os = "macos") {
        return Err("Colima setup runs on macOS.".into());
    }
    let mut log = String::new();
    let colima = resolve_tool("colima");
    let docker = resolve_tool("docker");
    let needs_packages =
        !command_succeeds(&colima, &["version"]) || !command_succeeds(&docker, &["--version"]);
    if needs_packages {
        if !install {
            return Err("Colima or Docker CLI is missing. Recheck your tools.".into());
        }
        let brew = resolve_tool("brew");
        if !command_succeeds(&brew, &["--version"]) {
            return Err("Install Homebrew from https://brew.sh, then try again.".into());
        }
        let output = run_logged(&brew, &["install", "colima", "docker"], &mut log)?;
        if !output {
            return Ok(ColimaSetupResult {
                ok: false,
                detail: "Homebrew could not install Colima.".into(),
                log,
                environment: collect_environment(root),
            });
        }
    }
    let colima = resolve_tool("colima");
    if !command_succeeds(&colima, &["status"])
        && !tool_output(&colima, &["list", "--json"]).is_some_and(|list| listed_running(&list))
    {
        let reading = memory_reading();
        let (cpus, memory) = colima_vm_size(reading.total_gb, reading.available_gb);
        let cpu = cpus.to_string();
        let mem = memory.to_string();
        let started = run_logged(
            &colima,
            &[
                "start",
                "--activate=false",
                "--vm-type",
                "vz",
                "--vz-rosetta",
                "--cpu",
                &cpu,
                "--memory",
                &mem,
            ],
            &mut log,
        )?;
        if !started {
            return Ok(ColimaSetupResult {
                ok: false,
                detail: "Colima did not start.".into(),
                log,
                environment: collect_environment(root),
            });
        }
    }
    let environment = collect_environment(root);
    let ok = environment.runtimes.readiness(LinuxRuntime::Colima) == Readiness::Ready;
    Ok(ColimaSetupResult {
        ok,
        detail: if ok {
            "Colima is running.".into()
        } else {
            format!("Docker did not respond. Check docker context ls. If no other jobs are running, restart Colima with {COLIMA_RECOVERY}")
        },
        log,
        environment,
    })
}

fn run_logged(program: &str, args: &[&str], log: &mut String) -> Result<bool, String> {
    log.push_str(&format!("$ {program} {}\n", args.join(" ")));
    let output = Command::new(program)
        .args(args)
        .env("PATH", tool_path())
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .output()
        .map_err(|err| format!("{program}: {err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.trim().is_empty() {
        log.push_str(stdout.trim());
        log.push('\n');
    }
    if !stderr.trim().is_empty() {
        log.push_str(stderr.trim());
        log.push('\n');
    }
    Ok(output.status.success())
}

fn tool_path() -> String {
    let current = std::env::var("PATH").unwrap_or_default();
    format!("/opt/homebrew/bin:/usr/local/bin:{current}")
}

fn host_os() -> (String, String) {
    if cfg!(target_os = "macos") {
        (
            "macos".into(),
            command_line("sw_vers", &["-productVersion"]).unwrap_or_else(|| "unknown".into()),
        )
    } else if cfg!(target_os = "linux") {
        (
            "linux".into(),
            command_line("uname", &["-r"]).unwrap_or_else(|| "unknown".into()),
        )
    } else {
        ("other".into(), "unknown".into())
    }
}

pub(crate) fn command_succeeds(program: &str, args: &[&str]) -> bool {
    tool_output(program, args).is_some()
}

fn tool_output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = if Path::new(program)
        .file_name()
        .is_some_and(|n| n == "docker")
    {
        docker_command(program)
    } else {
        Command::new(program)
    };
    command.args(args);
    if Path::new(program)
        .file_name()
        .is_some_and(|name| name == "colima")
    {
        command.env("PATH", tool_path());
    }
    read_command(command)
}

fn read_command(mut command: Command) -> Option<String> {
    minirunner_core::runner::read_tool(&mut command, 5)
}

fn command_line(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperStatus {
    Configured,
    MissingConfigured,
    Available,
    Missing,
    Unknown,
}

// Deserialize only helper selectors. Never invoke a helper, query the keychain,
// display registry names or propagate Docker configuration errors to the UI.
#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct HelperConfig {
    creds_store: String,
    cred_helpers: std::collections::HashMap<String, String>,
}

fn helper_status(config: HelperConfig, exists: impl Fn(&str) -> bool) -> HelperStatus {
    let configured = std::iter::once(&config.creds_store)
        .chain(config.cred_helpers.values())
        .filter(|s| !s.is_empty());
    let mut found = false;
    for suffix in configured {
        if !suffix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        {
            return HelperStatus::Unknown;
        }
        if !exists(&format!("docker-credential-{suffix}")) {
            return HelperStatus::MissingConfigured;
        }
        found = true;
    }
    if found {
        HelperStatus::Configured
    } else if exists("docker-credential-osxkeychain") || exists("docker-credential-desktop") {
        HelperStatus::Available
    } else {
        HelperStatus::Missing
    }
}

pub fn registry_helper() -> HelperStatus {
    let Some(dir) = std::env::var_os("DOCKER_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".docker")))
    else {
        return HelperStatus::Unknown;
    };
    let config = match std::fs::File::open(dir.join("config.json")) {
        Ok(file) => match serde_json::from_reader(file) {
            Ok(config) => config,
            Err(_) => return HelperStatus::Unknown,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HelperConfig::default(),
        Err(_) => return HelperStatus::Unknown,
    };
    helper_status(config, docker_helper_available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_context_is_rejected_before_query_and_local_uses_selected_context() {
        assert_eq!(
            list_local(LinuxRuntime::Docker, |args| {
                assert_eq!(args[0], "context");
                Some("ssh://example.invalid".into())
            }),
            Err(ListError::NonLocal)
        );
        let rows = list_local(LinuxRuntime::Colima, |args| {
            if args[0] == "context" {
                assert_eq!(args[2], "colima");
                Some("unix:///tmp/example.sock".into())
            } else {
                assert_eq!(args[1], "colima");
                assert_eq!(args[2], "ps");
                Some(String::new())
            }
        })
        .unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn spotlight_results_in_trash_or_install_staging_are_excluded_without_io() {
        for path in [
            "/Users/example/.Trash/Docker.app",
            "/Volumes/Data/.Trashes/501/Docker.app",
            "/Volumes/Data/.Trash-501/Tailscale.app",
            "/Library/com.docker.install/in_progress/Docker.app",
        ] {
            assert!(!application_location(Path::new(path)));
        }
        assert!(application_location(Path::new(
            "/Users/example/Applications/Other/Docker.app"
        )));
        assert!(application_location(Path::new(
            "/Applications/Tailscale.app"
        )));
    }

    #[test]
    fn helper_checks_only_executable_names() {
        let config = || {
            serde_json::from_str(r#"{"auths":{"sample":{}},"credsStore":"desktop","credHelpers":{"sample":"other"}}"#).unwrap()
        };
        assert_eq!(helper_status(config(), |_| true), HelperStatus::Configured);
        assert_eq!(
            helper_status(config(), |name| name == "docker-credential-desktop"),
            HelperStatus::MissingConfigured
        );
        assert_eq!(
            helper_status(HelperConfig::default(), |_| false),
            HelperStatus::Missing
        );
        assert_eq!(
            helper_status(HelperConfig::default(), |n| n
                == "docker-credential-osxkeychain"),
            HelperStatus::Available
        );
        let unsafe_name = serde_json::from_str(r#"{"credsStore":"../invalid"}"#).unwrap();
        assert_eq!(
            helper_status(unsafe_name, |_| panic!()),
            HelperStatus::Unknown
        );
    }

    #[test]
    fn stale_colima_agent_needs_a_docker_check_and_is_not_treated_as_stopped() {
        for (name, expected) in [
            ("default", Readiness::Unreachable),
            ("other", Readiness::Stopped),
        ] {
            let facts = probe_runtimes(false, false, |_, args| match args {
                ["version"] | ["--version"] => Some("version".into()),
                ["list", "--json"] => Some(format!(r#"{{"name":"{name}","status":"Running"}}"#)),
                _ => None,
            });
            assert_eq!(facts.readiness(LinuxRuntime::Colima), expected);
        }
        assert!(!listed_running("invalid"));
    }

    #[test]
    fn cli_is_not_desktop_and_a_running_vm_needs_a_reachable_engine() {
        fn probe_runtimes(installed: bool, check: impl Fn(&str, &[&str]) -> bool) -> Runtimes {
            super::probe_runtimes(installed, false, |cmd, args| {
                check(cmd, args).then(|| "8308367360\n".into())
            })
        }
        let probe = probe_runtimes(false, |_, args| !args.contains(&"colima"));
        assert_eq!(
            probe.readiness(LinuxRuntime::Docker),
            Readiness::MissingRuntime
        );
        assert_eq!(
            probe.readiness(LinuxRuntime::Colima),
            Readiness::Unreachable
        );
        let probe = probe_runtimes(true, |_, args| args != ["--version"]);
        assert_eq!(probe.readiness(LinuxRuntime::Colima), Readiness::MissingCli);
        assert_eq!(probe.readiness(LinuxRuntime::Docker), Readiness::MissingCli);
        let probe = probe_runtimes(true, |program, args| {
            program != "pgrep" && !args.contains(&"desktop-linux")
        });
        assert_eq!(probe.readiness(LinuxRuntime::Docker), Readiness::Stopped);
        let probe = probe_runtimes(true, |_, args| args != ["status"]);
        assert_eq!(probe.readiness(LinuxRuntime::Colima), Readiness::Stopped);
        assert_eq!(probe.readiness(LinuxRuntime::Docker), Readiness::Ready);
        let probe = probe_runtimes(true, |_, args| !args.contains(&"desktop-linux"));
        assert_eq!(
            probe.readiness(LinuxRuntime::Docker),
            Readiness::Unreachable
        );
        assert_eq!(probe.readiness(LinuxRuntime::Colima), Readiness::Ready);
        assert_eq!(probe.colima.vm_memory_bytes, Some(8_308_367_360));
        assert_eq!(probe.colima.suggested_limits(16.), (1, 6));
    }

    #[test]
    fn orbstack_requires_its_own_app_and_docker_context() {
        let probe = |installed, cli, running, reachable: bool| {
            probe_runtimes(false, installed, |_, args| match args {
                ["--version"] if cli => Some("Docker".into()),
                ["--context", "orbstack", "info", "--format", "{{.MemTotal}}"] => {
                    assert!(installed && cli);
                    reachable.then(|| "8308367360\n".into())
                }
                ["-x", "OrbStack"] if running => Some("42".into()),
                ["version"] | ["--version"] | ["-x", "OrbStack"] => None,
                _ => panic!("unexpected probe {args:?}"),
            })
        };
        let orb = LinuxRuntime::OrbStack;
        for (installed, cli, running, reachable, state) in [
            (false, true, true, true, Readiness::MissingRuntime),
            (true, false, true, true, Readiness::MissingCli),
            (true, true, false, false, Readiness::Stopped),
            (true, true, true, false, Readiness::Unreachable),
            (true, true, false, true, Readiness::Ready),
        ] {
            let facts = probe(installed, cli, running, reachable);
            assert_eq!(facts.readiness(orb), state);
            assert!(!facts.desktop.installed && !facts.colima.installed);
            assert_eq!(
                facts.orbstack.vm_memory_bytes,
                (state == Readiness::Ready).then_some(8_308_367_360)
            );
        }
    }

    #[test]
    fn list_only_running_in_selected_context() {
        for (runtime, name) in [
            (LinuxRuntime::Docker, "desktop-linux"),
            (LinuxRuntime::Colima, "colima"),
            (LinuxRuntime::OrbStack, "orbstack"),
        ] {
            assert_eq!(
                list_args(runtime),
                [
                    "--context",
                    name,
                    "ps",
                    "--format",
                    "{{.Names}}\t{{.Image}}\t{{.Status}}"
                ]
            );
        }
        assert!(parse_containers("").unwrap().is_empty());
        let rows = parse_containers(
            "db\tpostgres:17\tUp 2 hours (healthy)\nworker\torg/image:v1\tUp 1 minute\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].status, "Up 2 hours (healthy)");
        assert_eq!(rows[1].name, "worker");
        assert_eq!(rows[1].image, "org/image:v1");
        assert_eq!(parse_containers("bad row"), Err(ListError::InvalidOutput));
    }
}
