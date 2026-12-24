//! Persistent GitHub runner identities for trusted private repositories.
//! The non-secret identifiers below are sufficient to reopen the Docker volumes.
//! Registration tokens never enter Config, snapshots, or runner command lines.
use crate::config::{
    github_target_error, AuthMode, Config, GithubConfig, LinuxRuntime, OsMode, Scope, MAX_RUNNERS,
};
use serde::{Deserialize, Serialize};

mod setup;
mod sharing;
pub(crate) use setup::VOLUME_LABEL;
pub use setup::{
    inspect, inspect_selection, latest_check, register, verify_access, QueuePoller, Repository,
};
pub use sharing::{
    bindings, repositories, Additional, Binding, Group, RepositoryRef, Review, Selection, Sharing,
};

pub const DEFAULT_COUNT: u32 = 2;

pub fn validate_count(count: u32) -> Result<(), String> {
    if (1..=MAX_RUNNERS).contains(&count) {
        Ok(())
    } else {
        Err(format!("Choose between 1 and {MAX_RUNNERS} fixed runners."))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub key: String,
    pub runner_id: u64,
}

impl Identity {
    pub fn valid(&self) -> bool {
        self.runner_id != 0 && crate::manifest::is_state_token(&self.key)
    }

    pub fn name(&self) -> String {
        format!("mr-fixed-{}", self.key)
    }

    pub fn volume(&self) -> String {
        format!("minirunner-{}-identity", self.name())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registrations {
    /// GitHub ID of the registration target. For a runner group this is the organization ID.
    pub repository_id: u64,
    // Keep the original TOML array format so two-runner installs load unchanged.
    pub slots: Vec<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<Sharing>,
}

impl Registrations {
    pub fn valid(&self) -> bool {
        self.repository_id > 0
            && !self.slots.is_empty()
            && valid_journal(&self.slots)
            && self.slots.iter().all(Identity::valid)
            && self.valid_sharing()
    }
}

// Only the last registration in a journal can still be in flight.
fn valid_journal(slots: &[Identity]) -> bool {
    slots.len() <= MAX_RUNNERS as usize
        && slots.iter().enumerate().all(|(i, slot)| {
            crate::manifest::is_state_token(&slot.key)
                && (slot.runner_id != 0 || i + 1 == slots.len())
                && !slots[..i]
                    .iter()
                    .any(|prev| prev.key == slot.key || prev.runner_id == slot.runner_id)
        })
}

/// Only a bare owner/repo or a canonical github.com repository link is accepted.
pub fn repository(input: &str) -> Result<String, String> {
    let input = input.trim();
    let name = input.strip_prefix("https://github.com/").unwrap_or(input);
    let name = name.strip_suffix('/').unwrap_or(name);
    if github_target_error(Scope::Repo, name).is_some() || name.chars().any(char::is_whitespace) {
        return Err(
            "Enter a private repository as owner/repo or https://github.com/owner/repo.".into(),
        );
    }
    Ok(name.to_owned())
}

pub(crate) fn validate_config(config: &Config) -> Result<(), String> {
    let g = &config.github;
    if !config.is_fixed() {
        if g.fixed.is_some() {
            return Err("Fixed runner IDs require fixed mode.".into());
        }
        return Ok(());
    }
    let r = &config.runners;
    let routing = &config.router;
    if !sharing::valid_targets(g)
        || !g.private_repos_only
        || !g.repositories.is_empty()
        || !g.weights.is_empty()
        || !g.fixed.as_ref().is_some_and(|registrations| {
            registrations.valid() && registrations.slots.len() == r.max_concurrent as usize
        })
        || !g.app_id.is_empty()
        || !g.installation_id.is_empty()
        || g.device_app.is_some()
        || g.device_public
        || g.app_organization.is_some()
        || g.app_billing
        || !g.key_slot.is_empty()
        || r.os_mode != OsMode::Linux
        || r.min_idle != r.max_concurrent
        || r.max_idle != r.max_concurrent
        || routing.free_pool.is_some()
        || routing.github_enabled
        || routing.github_auto
        || routing.enabled
        || routing.pool_standby
        || routing.publish_state
        || routing.blacksmith_enabled
        || routing.blacksmith_offline
        || !routing.mac_enabled
    {
        return Err(
            "Fixed mode requires trusted private repositories, valid Linux runner identities and local routing only."
                .into(),
        );
    }
    Ok(())
}

/// Build the replacement in memory only after all registrations succeed.
pub fn configuration(
    base: &Config,
    target: &str,
    registrations: Registrations,
    runtime: LinuxRuntime,
    memory_gb: u32,
) -> Result<Config, String> {
    let count = registrations.slots.len() as u32;
    let mut config = base.clone();
    config.github = GithubConfig {
        scope: if registrations.group().is_some() {
            Scope::Org
        } else {
            Scope::Repo
        },
        target: if registrations.group().is_some() {
            target.to_owned()
        } else {
            repository(target)?
        },
        auth_mode: AuthMode::Fixed,
        fixed: Some(registrations),
        app_billing: false,
        ..Default::default()
    };
    config.router = crate::config::RouterConfig {
        github_enabled: false,
        ..Default::default()
    };
    let r = &mut config.runners;
    r.os_mode = OsMode::Linux;
    r.linux_runtime = runtime;
    r.min_idle = count;
    r.max_idle = count;
    crate::connect::set_limits(r, count, memory_gb);
    config.onboarding_completed = true;
    config.validate().map_err(|e| e.to_string())?;
    Ok(config)
}

#[cfg(test)]
pub(crate) fn test_config() -> Config {
    test_config_with_count(DEFAULT_COUNT)
}

#[cfg(test)]
pub(crate) fn test_config_with_count(count: u32) -> Config {
    configuration(
        &Config::default(),
        "acme/web",
        Registrations {
            repository_id: 11,
            sharing: None,
            slots: (1..=u64::from(count))
                .map(|id| Identity {
                    key: format!("{id:032x}"),
                    runner_id: id,
                })
                .collect(),
        },
        LinuxRuntime::Colima,
        2,
    )
    .unwrap()
}

#[cfg(test)]
pub(crate) fn test_shared(count: u32, org: bool) -> Config {
    let mut config = test_config_with_count(count);
    let saved = config.github.fixed.as_mut().unwrap();
    let repositories = ["acme/web", "acme/api", "acme/mobile"]
        .iter()
        .enumerate()
        .map(|(i, n)| RepositoryRef {
            id: 11 + i as u64,
            name: n.to_string(),
        })
        .collect::<Vec<_>>();
    saved.sharing = Some(if org {
        config.github.scope = Scope::Org;
        config.github.target = "acme".into();
        saved.repository_id = 77;
        Sharing::Organization {
            group: Group {
                id: 6,
                name: "Mac pool".into(),
                owner: "acme".into(),
                organization_id: 77,
            },
            repositories,
        }
    } else {
        let others = repositories
            .into_iter()
            .skip(1)
            .map(|repository| {
                let slots = saved
                    .slots
                    .iter()
                    .map(|s| Identity {
                        key: format!("{:032x}", repository.id * 100 + s.runner_id),
                        runner_id: s.runner_id,
                    })
                    .collect();
                Additional { repository, slots }
            })
            .collect();
        Sharing::Repositories { others }
    });
    config.validate().unwrap();
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_count_matches_every_idle_and_concurrency_limit() {
        assert_eq!(DEFAULT_COUNT, 2);
        for count in 1..=MAX_RUNNERS {
            let c = test_config_with_count(count);
            assert_eq!(c.runners.min_idle, count);
            assert_eq!(c.runners.max_idle, count);
            assert_eq!(c.runners.max_concurrent, count);
            let raw = c.to_toml().unwrap();
            assert_eq!(
                raw.matches("[[github.fixed.slots]]").count(),
                count as usize
            );
            assert_eq!(Config::parse(&raw).unwrap(), c);
            assert_eq!(crate::config::route_yaml(&c), "runs-on: self-hosted");
        }
        for count in [0, MAX_RUNNERS + 1, u32::MAX] {
            assert!(validate_count(count).is_err());
        }
        let mut ids = test_config_with_count(MAX_RUNNERS).github.fixed.unwrap();
        let mut invalid = ids.clone();
        invalid.slots.last_mut().unwrap().key = ids.slots[0].key.clone();
        assert!(!invalid.valid());
        invalid = ids.clone();
        invalid.slots.last_mut().unwrap().runner_id = ids.slots[2].runner_id;
        assert!(!invalid.valid());
        ids.slots.push(Identity {
            key: "f".repeat(32),
            runner_id: 999,
        });
        assert!(!ids.valid());
        ids.slots.clear();
        assert!(!ids.valid());
    }

    #[test]
    fn only_canonical_repository_paths_are_accepted() {
        for name in ["acme/web", "https://github.com/acme/web/", " acme/web "] {
            assert_eq!(repository(name).unwrap(), "acme/web");
        }
        for name in [
            "org",
            "a/b/c",
            "org/..",
            "https://example.com/acme/web",
            "acme/web#bad",
            "acme/bad?name",
            "org/a,b",
            "../other",
            "--help",
        ] {
            assert!(repository(name).is_err(), "{name}");
        }
    }

    #[test]
    fn fixed_is_private_local_and_round_trips_without_an_app_grant() {
        let c = test_config();
        let raw = c.to_toml().unwrap();
        assert_eq!(Config::parse(&raw).unwrap(), c);
        assert_eq!(c.local_label(), "self-hosted");
        assert!(!Config::default().is_fixed());
        let changes: &[fn(&mut Config)] = &[
            |c| c.github.scope = Scope::Org,
            |c| c.github.private_repos_only = false,
            |c| c.router.github_auto = true,
            |c| c.router.github_enabled = true,
            |c| c.router.enabled = true,
            |c| c.router.pool_standby = true,
            |c| c.router.free_pool = Some(Default::default()),
            |c| c.github.app_id = "123".into(),
            |c| c.github.auth_mode = AuthMode::Pat,
            |c| c.runners.max_concurrent = 3,
            |c| c.runners.min_idle = 1,
            |c| c.github.fixed = None,
            |c| c.github.fixed.as_mut().unwrap().slots[1].runner_id = 1,
            |c| c.github.fixed.as_mut().unwrap().slots[0].key = "../../dir".into(),
        ];
        for change in changes {
            let mut invalid = c.clone();
            change(&mut invalid);
            assert!(invalid.validate().is_err());
        }
    }
}
