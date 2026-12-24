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
    /// Docker's reported VM memory, independent of host RAM.
    #[serde(default)]
    pub vm_memory_bytes: Option<u64>,
}

impl RuntimeStatus {
    pub fn vm_memory_gb(self) -> Option<f64> {
        self.vm_memory_bytes
            .filter(|&n| n > 0)
            .map(|n| n as f64 / 1_073_741_824.)
    }
    pub fn suggested_limits(self, available_ram_gb: f64) -> (u32, u32) {
        self.initial_limits(available_ram_gb, false)
    }

    pub fn fixed_memory_gb(self, available_ram_gb: f64, count: u32) -> u32 {
        let available = self
            .vm_memory_gb()
            .map_or(available_ram_gb, |vm| vm.min(available_ram_gb));
        (crate::config::linux_memory_cap_gb(available, 0.) / count.max(1)).clamp(1, 6)
    }

    /// Container limits are ceilings, so warn about overcommit without preventing setup.
    pub fn overcommitted_vm_gb(self, count: u32, memory_gb: u32) -> Option<f64> {
        self.vm_memory_gb()
            .filter(|vm| f64::from(count) * f64::from(memory_gb) > *vm)
    }

    pub fn initial_limits(self, available_ram_gb: f64, pool: bool) -> (u32, u32) {
        let available = self
            .vm_memory_gb()
            .map_or(available_ram_gb, |vm| vm.min(available_ram_gb));
        // Leave the usual OS headroom. An 8 GiB VM reports slightly less
        // than 8 GiB to Docker but can still fit two 3 GiB pool workers.
        let room = crate::config::linux_memory_cap_gb(available, 0.);
        let minimum_for_two = if pool { 6 } else { 8 };
        let slots = if room >= minimum_for_two { 2 } else { 1 };
        (slots, (room / slots).clamp(1, 6))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runtimes {
    pub docker_cli: bool,
    pub desktop: RuntimeStatus,
    pub colima: RuntimeStatus,
    #[serde(default)]
    pub orbstack: RuntimeStatus,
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
    /// Only used on the very first probe. Never override a user's choice.
    pub fn recommended(&self) -> LinuxRuntime {
        LinuxRuntime::ALL
            .into_iter()
            .find(|&r| self.readiness(r) == Readiness::Ready)
            .or_else(|| {
                LinuxRuntime::ALL
                    .into_iter()
                    .find(|&r| self.status(r).installed)
            })
            .unwrap_or(LinuxRuntime::Colima)
    }

    pub fn status(&self, runtime: LinuxRuntime) -> RuntimeStatus {
        match runtime {
            LinuxRuntime::Docker => self.desktop,
            LinuxRuntime::Colima => self.colima,
            LinuxRuntime::OrbStack => self.orbstack,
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

pub fn set_limits(runners: &mut crate::config::RunnersConfig, slots: u32, memory_gb: u32) {
    runners.max_concurrent = slots;
    runners.max_idle = runners.max_idle.min(slots);
    runners.min_idle = runners.min_idle.min(slots);
    runners.container_memory_gb = memory_gb;
    runners.node_max_old_space_mb = runners
        .node_max_old_space_mb
        .min(memory_gb.saturating_mul(1024));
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
    #[serde(default)]
    pub available_ram_gb: f64,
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
            AuthMode::Fixed => "fixed",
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

    let (disk_health, disk_detail) = if probe.disk_free_gb
        >= crate::config::DEFAULT_DISK_WATERMARK_GIB as f64
    {
        (
            "ok",
            format!(
                "{:.1} GiB free of {:.1} GiB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    } else if probe.disk_free_gb >= 12.0 {
        tips.push(
            "Disk space is low. Check the cleanup threshold and protected caches in the Cache tab."
                .into(),
        );
        (
            "warn",
            format!(
                "{:.1} GiB free of {:.1} GiB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    } else {
        tips.push(
            "Free disk is under the default 12 GiB hard floor. Check the limit before starting workers."
                .into(),
        );
        (
            "bad",
            format!(
                "{:.1} GiB free of {:.1} GiB",
                probe.disk_free_gb, probe.disk_total_gb
            ),
        )
    };

    let runtimes = probe.runtimes;
    let runtime =
        |r: LinuxRuntime| runtime_card(r.as_str(), r.display_name(), runtimes.readiness(r));
    if !runtimes.docker_cli {
        tips.push("Install the Docker CLI for Colima or open OrbStack or Docker Desktop to set up their bundled tools.".into());
    }

    EnvironmentReport {
        runtimes,
        os_name: probe.os_name.clone(),
        os_version: probe.os_version.clone(),
        ram_gb: probe.ram_gb,
        available_ram_gb: probe.available_ram_gb,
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
            runtime(LinuxRuntime::Colima),
            runtime(LinuxRuntime::OrbStack),
            runtime(LinuxRuntime::Docker),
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

    #[test]
    fn pool_prefers_two_workers_without_exceeding_the_host_or_vm_budget() {
        let runtime = RuntimeStatus {
            vm_memory_bytes: Some(8_308_367_360),
            ..Default::default()
        };
        assert_eq!(runtime.initial_limits(16., true), (2, 3));
        assert_eq!(runtime.initial_limits(6.9, true), (1, 5));
        assert_eq!(runtime.initial_limits(16., false), (1, 6));
        assert_eq!(RuntimeStatus::default().initial_limits(20., true), (2, 6));
    }

    #[test]
    fn recommend_orbstack_when_it_is_the_available_engine() {
        let mut runtimes = Runtimes::default();
        runtimes.orbstack.installed = true;
        assert_eq!(runtimes.recommended(), LinuxRuntime::OrbStack);
        assert_eq!(
            runtimes.readiness(LinuxRuntime::OrbStack),
            Readiness::MissingCli
        );
        runtimes.docker_cli = true;
        runtimes.colima.installed = true;
        runtimes.orbstack.running = true;
        assert_eq!(
            runtimes.readiness(LinuxRuntime::OrbStack),
            Readiness::Unreachable
        );
        runtimes.orbstack.reachable = true;
        assert_eq!(runtimes.recommended(), LinuxRuntime::OrbStack);
        runtimes.colima = runtimes.orbstack;
        assert_eq!(runtimes.recommended(), LinuxRuntime::Colima);
    }

    #[test]
    fn recommend_a_running_engine_and_limits_that_fit_the_mac() {
        let mut facts = Runtimes::default();
        assert_eq!(facts.recommended(), LinuxRuntime::Colima);
        facts.desktop.installed = true;
        assert_eq!(facts.recommended(), LinuxRuntime::Docker);
        facts.colima.installed = true;
        facts.docker_cli = true;
        facts.desktop.running = true;
        facts.desktop.reachable = true;
        assert_eq!(facts.recommended(), LinuxRuntime::Docker);
        facts.colima = facts.desktop;
        assert_eq!(facts.recommended(), LinuxRuntime::Colima);
        assert_eq!(facts.colima.suggested_limits(20.), (2, 6));
        facts.colima.vm_memory_bytes = Some(8 * 1_073_741_824);
        assert_eq!(facts.colima.suggested_limits(20.), (1, 6));
        assert_eq!(facts.colima.suggested_limits(4.), (1, 3));
        assert_eq!(facts.desktop.suggested_limits(20.), (2, 6));
        for (available, expected) in [
            (1., (1, 1)),
            (3.9, (1, 2)),
            (8., (1, 6)),
            (9., (2, 4)),
            (32., (2, 6)),
        ] {
            let (slots, memory) = RuntimeStatus::default().suggested_limits(available);
            assert_eq!((slots, memory), expected);
            let mut c = Config::default();
            set_limits(&mut c.runners, slots, memory);
            c.validate().unwrap();
            assert!(c.runners.max_idle <= slots);
            assert!(c.runners.node_max_old_space_mb <= memory * 1024);
        }
    }

    #[test]
    fn fixed_memory_suggestion_reserves_headroom_and_scales_with_count() {
        let runtime = RuntimeStatus {
            vm_memory_bytes: Some(9 * 1_073_741_824),
            ..Default::default()
        };
        for (count, memory) in [(1, 6), (2, 4), (3, 2), (4, 2), (8, 1)] {
            assert_eq!(runtime.fixed_memory_gb(32., count), memory);
        }
        assert_eq!(runtime.fixed_memory_gb(5., 2), 2);
        assert_eq!(runtime.fixed_memory_gb(3., 8), 1);
        assert_eq!(runtime.overcommitted_vm_gb(3, 3), None);
        assert_eq!(runtime.overcommitted_vm_gb(5, 2), Some(9.));
        assert_eq!(RuntimeStatus::default().overcommitted_vm_gb(8, 12), None);
    }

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
                    vm_memory_bytes: None,
                },
                orbstack: RuntimeStatus::default(),
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                    vm_memory_bytes: None,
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
                    vm_memory_bytes: None,
                },
                orbstack: RuntimeStatus::default(),
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                    vm_memory_bytes: None,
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
                    vm_memory_bytes: None,
                },
                orbstack: RuntimeStatus::default(),
                colima: RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                    vm_memory_bytes: None,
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
        assert!(missing.tips.iter().any(|tip| tip.contains("12 GiB")));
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
                    vm_memory_bytes: None,
                },
                orbstack: RuntimeStatus::default(),
                colima: RuntimeStatus {
                    installed: true,
                    running: true,
                    reachable: true,
                    vm_memory_bytes: None,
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
