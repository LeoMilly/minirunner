//! Pure checks for the GitHub connection test and the first-run environment
//! screen. The Rust host collects HTTP status codes and host facts. These
//! functions decide what the dashboard should show.

use serde::{Deserialize, Serialize};

use crate::config::{AuthMode, GithubConfig, LinuxRuntime, Scope};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionEvidence {
    pub auth_status: u16,
    pub auth_detail: String,
    pub target_status: u16,
    pub target_private: Option<bool>,
    pub target_detail: String,
    pub runners_status: u16,
    pub runners_detail: String,
    pub variables_status: u16,
    pub variables_detail: String,
}

impl ConnectionEvidence {
    pub fn auth_failed(detail: impl Into<String>) -> Self {
        let detail = detail.into();
        Self {
            auth_status: 0,
            auth_detail: detail,
            target_status: 0,
            target_private: None,
            target_detail: "not checked".into(),
            runners_status: 0,
            runners_detail: "not checked".into(),
            variables_status: 0,
            variables_detail: "not checked".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionReport {
    pub auth_ok: bool,
    pub private_ok: bool,
    pub rejected_public: bool,
    pub runners_ok: bool,
    pub variables_ok: bool,
    pub target: String,
    pub scope: String,
    pub auth_mode: String,
    pub checks: Vec<PermissionCheck>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnvironmentProbe {
    pub os_name: String,
    pub os_version: String,
    pub ram_gb: f64,
    pub available_ram_gb: f64,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub runtimes: Runtimes,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeStatus {
    pub installed: bool,
    pub running: bool,
    pub reachable: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runtimes {
    pub docker_cli: bool,
    pub desktop: RuntimeStatus,
    pub colima: RuntimeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    MissingRuntime,
    MissingCli,
    Stopped,
    Unreachable,
    Ready,
}

impl Runtimes {
    pub fn status(&self, runtime: LinuxRuntime) -> RuntimeStatus {
        match runtime {
            LinuxRuntime::Docker => self.desktop,
            LinuxRuntime::Colima => self.colima,
        }
    }

    pub fn readiness(&self, runtime: LinuxRuntime) -> Readiness {
        let status = self.status(runtime);
        if !status.installed {
            Readiness::MissingRuntime
        } else if !self.docker_cli {
            Readiness::MissingCli
        } else if !status.running {
            Readiness::Stopped
        } else if !status.reachable {
            Readiness::Unreachable
        } else {
            Readiness::Ready
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusCard {
    pub id: String,
    pub title: String,
    pub health: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentReport {
    pub runtimes: Runtimes,
    pub os_name: String,
    pub os_version: String,
    pub ram_gb: f64,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub cards: Vec<StatusCard>,
    pub tips: Vec<String>,
}

pub fn visibility_url(scope: Scope, target: &str) -> String {
    match scope {
        Scope::Org => format!("https://api.github.com/orgs/{target}"),
        Scope::Repo => format!("https://api.github.com/repos/{target}"),
    }
}

pub fn runners_probe_url(scope: Scope, target: &str) -> String {
    match scope {
        Scope::Org => format!("https://api.github.com/orgs/{target}/actions/runners?per_page=1"),
        Scope::Repo => format!("https://api.github.com/repos/{target}/actions/runners?per_page=1"),
    }
}

pub fn variables_probe_url(scope: Scope, target: &str) -> String {
    crate::github::variables_collection_url(scope, target)
}

pub fn private_flag(body: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value.get("private")?.as_bool()
}

pub fn http_detail(status: u16, body: &str) -> String {
    if (200..300).contains(&status) {
        return format!("HTTP {status}");
    }
    let trimmed: String = body
        .chars()
        .filter(|ch| !ch.is_control())
        .take(160)
        .collect();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status} {trimmed}")
    }
}

fn successful(status: u16) -> bool {
    (200..300).contains(&status)
}

pub fn assess_connection(github: &GithubConfig, evidence: &ConnectionEvidence) -> ConnectionReport {
    let auth_ok = successful(evidence.auth_status);
    let rejected_public = evidence.target_private == Some(false);
    let private_ok = match github.scope {
        Scope::Repo => successful(evidence.target_status) && evidence.target_private == Some(true),
        Scope::Org => successful(evidence.target_status) && !rejected_public,
    };
    let runners_ok = successful(evidence.runners_status);
    let variables_ok = successful(evidence.variables_status);
    let private_detail = if rejected_public {
        "Public repositories are rejected. MiniRunner only serves private repositories.".into()
    } else if private_ok && github.scope == Scope::Repo {
        "Repository is private.".into()
    } else if private_ok {
        "Organization is visible to this credential. The route job still refuses public repositories.".into()
    } else {
        evidence.target_detail.clone()
    };
    let summary = if !auth_ok {
        "GitHub credentials were rejected.".into()
    } else if rejected_public {
        "This target is public. MiniRunner only serves private repositories.".into()
    } else if auth_ok && private_ok && runners_ok && variables_ok {
        "Authenticated, the target is private, and runner and variable access both succeeded."
            .into()
    } else {
        "Some GitHub checks failed.".into()
    };
    ConnectionReport {
        auth_ok,
        private_ok,
        rejected_public,
        runners_ok,
        variables_ok,
        target: github.target.clone(),
        scope: match github.scope {
            Scope::Repo => "repo",
            Scope::Org => "org",
        }
        .into(),
        auth_mode: match github.auth_mode {
            AuthMode::GithubApp => "github_app",
            AuthMode::Pat => "pat",
        }
        .into(),
        checks: vec![
            PermissionCheck {
                name: "Authentication".into(),
                ok: auth_ok,
                detail: evidence.auth_detail.clone(),
            },
            PermissionCheck {
                name: "Private target".into(),
                ok: private_ok && !rejected_public,
                detail: private_detail,
            },
            PermissionCheck {
                name: "Runner access".into(),
                ok: runners_ok,
                detail: evidence.runners_detail.clone(),
            },
            PermissionCheck {
                name: "Variables access".into(),
                ok: variables_ok,
                detail: evidence.variables_detail.clone(),
            },
        ],
        summary,
    }
}

/// CPU count and memory GiB for `colima start` on this Mac.
/// VM memory comes from RAM that is available right now, leaving 1 GB unused.
pub fn colima_vm_size(ram_gb: f64, available_gb: f64) -> (u32, u32) {
    let memory = ((available_gb - 1.0).floor() as i64).clamp(1, 64) as u32;
    let cpus = if ram_gb >= 24.0 {
        10
    } else if ram_gb >= 16.0 {
        8
    } else if ram_gb >= 8.0 {
        4
    } else {
        2
    };
    (cpus, memory)
}

pub fn assess_environment(probe: &EnvironmentProbe) -> EnvironmentReport {
    let mut tips = Vec::new();

    let os_health = if probe.os_name == "macos" {
        "ok"
    } else {
        "warn"
    };
    let os_detail = if probe.os_version.trim().is_empty() {
        format!("{} unknown", probe.os_name)
    } else {
        format!("{} {}", probe.os_name, probe.os_version)
    };
    if probe.os_name != "macos" {
        tips.push(
            "Auto-restart KeepAlive is available on macOS. The rest of the dashboard still works here."
                .into(),
        );
    }

    let ram_detail = format!(
        "{:.1} GB total, {:.1} GB available",
        probe.ram_gb, probe.available_ram_gb
    );
    let (ram_health, ram_detail) = if probe.ram_gb < 8.0 {
        tips.push("RAM is under 8 GB. Use one small worker.".into());
        ("bad", ram_detail)
    } else if probe.available_ram_gb < 4.0 || probe.ram_gb < 16.0 {
        tips.push("Worker memory is limited by available RAM, after the OS and other apps.".into());
        ("warn", ram_detail)
    } else {
        ("ok", ram_detail)
    };

    let (disk_health, disk_detail) = if probe.disk_free_gb >= 25.0 {
        (
            "ok",
            format!(
                "{:.1} GB free of {:.1} GB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    } else if probe.disk_free_gb >= 12.0 {
        tips.push("Free disk is under the 25 GB cache watermark. Cleanup will run sooner.".into());
        (
            "warn",
            format!(
                "{:.1} GB free of {:.1} GB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    } else {
        tips.push(
            "Free disk is under the 12 GB hard floor. MiniRunner will not start new workers until you free space."
                .into(),
        );
        (
            "bad",
            format!(
                "{:.1} GB free of {:.1} GB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    };

    let runtimes = probe.runtimes;
    let colima = runtime_card("colima", "Colima", runtimes.readiness(LinuxRuntime::Colima));
    let docker = runtime_card(
        "docker",
        "Docker Desktop",
        runtimes.readiness(LinuxRuntime::Docker),
    );
    if !runtimes.docker_cli {
        tips.push("Install the Docker CLI for Colima or use Docker Desktop’s bundled CLI.".into());
    }

    EnvironmentReport {
        runtimes,
        os_name: probe.os_name.clone(),
        os_version: probe.os_version.clone(),
        ram_gb: probe.ram_gb,
        disk_free_gb: probe.disk_free_gb,
        disk_total_gb: probe.disk_total_gb,
        cards: vec![
            StatusCard {
                id: "os".into(),
                title: "Operating system".into(),
                health: os_health.into(),
                detail: os_detail,
            },
            StatusCard {
                id: "ram".into(),
                title: "Memory".into(),
                health: ram_health.into(),
                detail: ram_detail,
            },
            StatusCard {
                id: "disk".into(),
                title: "Disk".into(),
                health: disk_health.into(),
                detail: disk_detail,
            },
            colima,
            docker,
        ],
        tips,
    }
}

fn runtime_card(id: &str, title: &str, state: Readiness) -> StatusCard {
    let detail = match state {
        Readiness::MissingRuntime => "Not installed",
        Readiness::MissingCli => "Docker CLI not found",
        Readiness::Stopped => "Installed but not running",
        Readiness::Unreachable => "Running but Docker engine unreachable",
        Readiness::Ready => "Running and Docker engine reachable",
    };
    StatusCard {
        id: id.into(),
        title: title.into(),
        health: if state == Readiness::Ready {
            "ok"
        } else {
            "warn"
        }
        .into(),
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn github() -> GithubConfig {
        let mut config = Config::default();
        config.github.scope = Scope::Repo;
        config.github.target = "acme/private-web".into();
        config.github.auth_mode = AuthMode::GithubApp;
        config.github
    }

    fn evidence_ok() -> ConnectionEvidence {
        ConnectionEvidence {
            auth_status: 200,
            auth_detail: "HTTP 200".into(),
            target_status: 200,
            target_private: Some(true),
            target_detail: "HTTP 200".into(),
            runners_status: 200,
            runners_detail: "HTTP 200".into(),
            variables_status: 200,
            variables_detail: "HTTP 200".into(),
        }
    }

    #[test]
    fn private_repo_with_runner_and_variable_access_passes() {
        let report = assess_connection(&github(), &evidence_ok());
        assert!(report.auth_ok);
        assert!(report.private_ok);
        assert!(!report.rejected_public);
        assert!(report.runners_ok);
        assert!(report.variables_ok);
        assert_eq!(report.checks.len(), 4);
        assert!(report.checks.iter().all(|check| check.ok));
        assert!(report.summary.contains("succeeded"));
        assert_eq!(private_flag(r#"{"private":true}"#), Some(true));
        assert_eq!(private_flag(r#"{"private":false}"#), Some(false));
        assert_eq!(private_flag("{}"), None);
    }

    #[test]
    fn public_repositories_are_rejected() {
        let mut evidence = evidence_ok();
        evidence.target_private = Some(false);
        let report = assess_connection(&github(), &evidence);
        assert!(report.auth_ok);
        assert!(!report.private_ok);
        assert!(report.rejected_public);
        assert!(report.summary.contains("public"));
        let private = report
            .checks
            .iter()
            .find(|check| check.name == "Private target")
            .unwrap();
        assert!(!private.ok);
        assert!(private.detail.contains("rejected"));
    }

    #[test]
    fn failed_auth_and_missing_permissions_are_separate_checks() {
        let mut evidence = evidence_ok();
        evidence.auth_status = 401;
        evidence.auth_detail = "HTTP 401".into();
        let report = assess_connection(&github(), &evidence);
        assert!(!report.auth_ok);
        assert!(report.summary.contains("rejected"));

        evidence = evidence_ok();
        evidence.runners_status = 403;
        evidence.runners_detail = "HTTP 403".into();
        evidence.variables_status = 404;
        evidence.variables_detail = "HTTP 404".into();
        let report = assess_connection(&github(), &evidence);
        assert!(report.auth_ok);
        assert!(report.private_ok);
        assert!(!report.runners_ok);
        assert!(!report.variables_ok);
        assert!(report.summary.contains("failed"));

        let failed = ConnectionEvidence::auth_failed("GitHub PAT is not in the Keychain");
        let report = assess_connection(&github(), &failed);
        assert!(!report.auth_ok);
        assert!(!report.private_ok);
        assert_eq!(report.checks[0].detail, "GitHub PAT is not in the Keychain");
    }

    #[test]
    fn organization_without_a_private_flag_is_accepted_when_visible() {
        let mut github = github();
        github.scope = Scope::Org;
        github.target = "acme".into();
        let mut evidence = evidence_ok();
        evidence.target_private = None;
        let report = assess_connection(&github, &evidence);
        assert!(report.private_ok);
        assert!(!report.rejected_public);
        assert!(report.checks[1].detail.contains("Organization is visible"));

        evidence.target_private = Some(false);
        let report = assess_connection(&github, &evidence);
        assert!(report.rejected_public);
        assert!(!report.private_ok);
    }

    #[test]
    fn colima_vm_leaves_headroom_on_a_16_gb_mac() {
        assert_eq!(colima_vm_size(16.0, 13.0), (8, 12));
        assert_eq!(colima_vm_size(16.0, 5.4), (8, 4));
        assert_eq!(colima_vm_size(12.0, 9.0), (4, 8));
        assert_eq!(colima_vm_size(32.0, 29.0), (10, 28));
    }

    #[test]
    fn environment_cards_follow_ram_disk_and_container_runtime() {
        let ready = assess_environment(&EnvironmentProbe {
            os_name: "macos".into(),
            os_version: "15.2".into(),
            ram_gb: 16.0,
            available_ram_gb: 10.0,
            disk_free_gb: 40.0,
            disk_total_gb: 256.0,
            runtimes: Runtimes {
                docker_cli: true,
                desktop: RuntimeStatus {
                    installed: true,
                    running: true,
                    reachable: true,
                },
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                },
            },
        });
        assert!(ready
            .cards
            .iter()
            .any(|card| card.id == "docker" && card.health == "ok"));
        assert!(ready.tips.is_empty());

        assert!(ready
            .cards
            .iter()
            .any(|card| card.id == "colima" && card.health == "warn"));

        let stopped = assess_environment(&EnvironmentProbe {
            os_name: "macos".into(),
            os_version: "15.2".into(),
            ram_gb: 16.0,
            available_ram_gb: 10.0,
            disk_free_gb: 40.0,
            disk_total_gb: 256.0,
            runtimes: Runtimes {
                docker_cli: true,
                desktop: RuntimeStatus {
                    installed: true,
                    running: false,
                    reachable: false,
                },
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                },
            },
        });
        assert!(stopped
            .cards
            .iter()
            .any(|card| card.id == "docker" && card.health == "warn"));
        assert!(stopped
            .cards
            .iter()
            .any(|card| card.detail == "Installed but not running"));

        let missing = assess_environment(&EnvironmentProbe {
            os_name: "linux".into(),
            os_version: "6.8".into(),
            ram_gb: 7.5,
            available_ram_gb: 2.0,
            disk_free_gb: 10.0,
            disk_total_gb: 40.0,
            runtimes: Runtimes {
                docker_cli: false,
                desktop: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                },
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                },
            },
        });
        assert!(missing
            .cards
            .iter()
            .any(|card| card.id == "ram" && card.health == "bad"));
        assert!(missing
            .cards
            .iter()
            .any(|card| card.id == "disk" && card.health == "bad"));
        assert!(missing
            .cards
            .iter()
            .any(|card| card.id == "os" && card.health == "warn"));
        assert!(missing.tips.iter().any(|tip| tip.contains("Docker CLI")));
        assert!(missing.tips.iter().any(|tip| tip.contains("12 GB")));
        assert!(missing.tips.iter().any(|tip| tip.contains("macOS")));

        let tight = assess_environment(&EnvironmentProbe {
            os_name: "macos".into(),
            os_version: "14.0".into(),
            ram_gb: 12.0,
            available_ram_gb: 6.0,
            disk_free_gb: 18.0,
            disk_total_gb: 256.0,
            runtimes: Runtimes {
                docker_cli: true,
                desktop: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                },
                colima: RuntimeStatus {
                    installed: true,
                    running: true,
                    reachable: true,
                },
            },
        });
        assert!(tight
            .cards
            .iter()
            .any(|card| card.id == "ram" && card.health == "warn"));
        assert!(tight
            .cards
            .iter()
            .any(|card| card.id == "disk" && card.health == "warn"));
        assert_eq!(
            tight.runtimes.readiness(LinuxRuntime::Colima),
            Readiness::Ready
        );
    }
}
