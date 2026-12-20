use minirunner_core::config::LinuxRuntime;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    let desktop = desktop_installed();
    let runtimes = probe_runtimes(desktop, command_succeeds);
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

fn desktop_installed() -> bool {
    installed_app(
        "Docker.app",
        "com.docker.backend",
        r#"kMDItemCFBundleIdentifier == "com.docker.docker""#,
    )
}

fn probe_runtimes(desktop_installed: bool, check: impl Fn(&str, &[&str]) -> bool) -> Runtimes {
    let docker = resolve_tool("docker");
    let colima = resolve_tool("colima");
    let docker_cli = check(&docker, &["--version"]);
    let engine = |runtime: LinuxRuntime| {
        docker_cli
            && check(
                &docker,
                &[
                    "--context",
                    runtime.docker_context().unwrap(),
                    "info",
                    "--format",
                    "{{.ServerVersion}}",
                ],
            )
    };
    let colima_installed = check(&colima, &["version"]);
    let colima_running = colima_installed && check(&colima, &["status"]);
    let desktop_reachable = desktop_installed && engine(LinuxRuntime::Docker);
    let desktop_running =
        desktop_reachable || (desktop_installed && check("pgrep", &["-x", "com.docker.backend"]));
    Runtimes {
        docker_cli,
        desktop: RuntimeStatus {
            installed: desktop_installed,
            running: desktop_running,
            reachable: desktop_reachable,
        },
        colima: RuntimeStatus {
            installed: colima_installed,
            running: colima_running,
            reachable: colima_running && engine(LinuxRuntime::Colima),
        },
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
    if !cfg!(target_os = "macos") {
        return Err("Colima setup runs on macOS.".into());
    }
    let mut log = String::new();
    let brew = resolve_tool("brew");
    if !command_succeeds(&brew, &["--version"]) {
        return Err(
            "Homebrew is not installed. Install Homebrew, then install Colima again.".into(),
        );
    }
    let colima = resolve_tool("colima");
    let docker = resolve_tool("docker");
    let needs_packages =
        !command_succeeds(&colima, &["version"]) || !command_succeeds(&docker, &["--version"]);
    if needs_packages {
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
    if !command_succeeds(&colima, &["status"]) {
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
            "Colima is installed, but the environment check did not see it running.".into()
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
    read_command(command).is_some()
}

// Read stdout concurrently so a long container list cannot fill the pipe.
// Only the short-lived diagnostic client is terminated on timeout.
fn read_command(mut command: Command) -> Option<String> {
    use std::time::{Duration, Instant};
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || std::io::read_to_string(stdout));
    let deadline = Instant::now() + Duration::from_secs(5);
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
    fn cli_is_not_desktop_and_a_running_vm_needs_a_reachable_engine() {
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
    }

    #[test]
    fn list_only_running_in_selected_context() {
        for (runtime, name) in [
            (LinuxRuntime::Docker, "desktop-linux"),
            (LinuxRuntime::Colima, "colima"),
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
