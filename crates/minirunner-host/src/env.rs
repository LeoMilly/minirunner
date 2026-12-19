use std::path::PathBuf;
use std::process::{Command, Stdio};

use minirunner_core::connect::{
    assess_environment, colima_vm_size, EnvironmentProbe, EnvironmentReport,
};
use minirunner_core::monitor::{disk_usage_gb, memory_reading};
use minirunner_core::runner::resolve_tool;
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
    let docker = resolve_tool("docker");
    let colima = resolve_tool("colima");
    let docker_version = command_line(&docker, &["--version"]);
    let docker_installed = docker_version.is_some() || command_succeeds(&docker, &["--version"]);
    let docker_running = command_succeeds(&docker, &["info"]);
    let orbstack_installed = std::path::Path::new("/Applications/OrbStack.app").exists()
        || command_succeeds("orb", &["version"]);
    let context = command_line(&docker, &["context", "show"]);
    let orbstack_running =
        command_succeeds("orbctl", &["status"]) || context.as_deref() == Some("orbstack");
    let colima_installed = command_succeeds(&colima, &["version"]);
    let colima_running = command_succeeds(&colima, &["status"]);
    let docker_detail = if docker_running {
        match docker_version {
            Some(version) => format!("{version} is running"),
            None => "Docker is running".into(),
        }
    } else if docker_installed {
        "Docker is installed but not running".into()
    } else {
        String::new()
    };
    let orbstack_detail = if orbstack_running {
        "OrbStack is running".into()
    } else if orbstack_installed {
        "OrbStack is installed but not running".into()
    } else {
        String::new()
    };
    let colima_detail = if colima_running {
        "Colima is running".into()
    } else if colima_installed {
        "Colima is installed but not running".into()
    } else {
        String::new()
    };
    assess_environment(&EnvironmentProbe {
        os_name,
        os_version,
        ram_gb: memory.total_gb,
        available_ram_gb: memory.available_gb,
        disk_free_gb,
        disk_total_gb,
        docker_installed,
        docker_running,
        docker_detail,
        orbstack_installed,
        orbstack_running,
        orbstack_detail,
        colima_installed,
        colima_running,
        colima_detail,
    })
}

pub fn install_colima(root: PathBuf) -> Result<ColimaSetupResult, String> {
    if !cfg!(target_os = "macos") {
        return Err("Colima setup runs on macOS.".into());
    }
    let mut log = String::new();
    let brew = resolve_tool("brew");
    if !command_succeeds(&brew, &["--version"]) {
        return Err("Homebrew is not installed. Install Homebrew, then install Colima again.".into());
    }
    let colima = resolve_tool("colima");
    let docker = resolve_tool("docker");
    let needs_packages =
        !command_succeeds(&colima, &["version"]) || !command_succeeds(&docker, &["--version"]);
    if needs_packages {
        let output = run_logged(
            &brew,
            &["install", "colima", "docker", "docker-compose"],
            &mut log,
        )?;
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
    let docker = resolve_tool("docker");
    let _ = run_logged(&docker, &["context", "use", "colima"], &mut log);
    let environment = collect_environment(root);
    let ok = environment
        .cards
        .iter()
        .any(|card| card.id == "colima" && card.health == "ok");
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

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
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
