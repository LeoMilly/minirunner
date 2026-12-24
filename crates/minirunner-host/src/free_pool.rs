//! Read provider-enforced limits, without handling Blacksmith credentials.
use minirunner_core::config::{github_target_error, Config, Scope};
use minirunner_core::free_pool::{blacksmith_limit, github_credit, Check, Checks};
use minirunner_core::github::{BillingUsage, GithubApi, GithubClient, HttpTransport};
use minirunner_core::timeutil::year_month;
use std::{path::PathBuf, process::Stdio, time::Duration};

/// Only public routing metadata is exported. Credentials stay in Keychain.
pub fn standby_config(config: &Config) -> Result<String, String> {
    config.validate().map_err(|e| e.to_string())?;
    let g = &config.github;
    if !config.onboarding_completed
        || !config.router.free_pool.is_some_and(|p| p.hosted())
        || g.app_organization != Some(true)
    {
        return Err("Connect an organization with the free pool first.".into());
    }
    minirunner_core::app_setup::numeric(&g.app_id)?;
    minirunner_core::app_setup::numeric(&g.installation_id)?;
    if g.repositories.len() > 3 {
        return Err("Configure up to three selected repositories per Worker. See cloudflare/standby/README.md.".into());
    }
    let (owner, _) = g
        .target
        .split_once('/')
        .ok_or("Missing repository owner.")?;
    let names = g
        .repositories
        .iter()
        .map(|r| {
            r.split_once('/')
                .map(|(_, name)| name)
                .ok_or("Invalid repository name.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut template: serde_json::Value =
        serde_json::from_str(include_str!("../../../cloudflare/standby/wrangler.jsonc"))
            .map_err(|_| "Cannot read Worker template.")?;
    template["name"] =
        serde_json::json!(format!("minirunner-standby-{}", owner.to_ascii_lowercase()));
    template["vars"] = serde_json::json!({"MR_OWNER":owner,"MR_REPOSITORIES":names.join(","),
        "MR_APP_ID":g.app_id,"MR_INSTALLATION_ID":g.installation_id});
    serde_json::to_string_pretty(&template).map_err(|_| "Cannot prepare Worker template.".into())
}

async fn blacksmith(owner: &str) -> Option<Check> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    blacksmith_for_home(home, owner).await
}

async fn blacksmith_for_home(home: PathBuf, owner: &str) -> Option<Check> {
    if !home.is_absolute() || github_target_error(Scope::Org, owner).is_some() {
        return None;
    }
    // No PATH lookup from a checkout, token arguments, interactive auth,
    // inherited API overrides or automatic updates in the background service.
    let cli = [
        home.join(".local/bin/blacksmith"),
        "/usr/local/bin/blacksmith".into(),
        "/opt/homebrew/bin/blacksmith".into(),
    ]
    .into_iter()
    .find(|p| p.is_file())?;
    let output = tokio::process::Command::new(cli)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
        .env("BLACKSMITH_DISABLE_AUTO_UPDATE", "1")
        .current_dir("/")
        .args([
            "usage", "limits", "--group", "runners", "--format", "json", "--org", owner,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !output.status.success() || output.stdout.len() > 64 * 1024 {
        return None;
    }
    Some(blacksmith_limit(
        owner,
        &serde_json::from_slice(&output.stdout).ok()?,
    ))
}

async fn github<T: HttpTransport>(api: &GithubClient<T>, now: u64) -> (Check, BillingUsage) {
    match api.actions_zero_budget().await {
        Ok(false) => return (Check::NoLimit, BillingUsage::default()),
        Err(_) => return (Check::Unknown, BillingUsage::default()),
        Ok(true) => {}
    }
    let (year, month) = year_month(now);
    let usage = api.billing_usage(year, month).await.unwrap_or_default();
    (github_credit(&usage), usage)
}

pub(super) async fn inspect<T: HttpTransport>(
    config: &Config,
    api: Option<&GithubClient<T>>,
    now: u64,
) -> (Checks, BillingUsage) {
    let policy = config.router.free_pool.unwrap_or_default();
    let Some((owner, _)) = config.github.target.split_once('/') else {
        return Default::default();
    };
    if config.github.app_organization != Some(true) {
        return Default::default();
    }
    let deadline = Duration::from_secs(8);
    let ((github, usage), blacksmith) = tokio::join!(
        async {
            if let Some(client) = api.filter(|_| policy.github) {
                tokio::time::timeout(deadline, github(client, now))
                    .await
                    .unwrap_or_default()
            } else {
                Default::default()
            }
        },
        async {
            if policy.blacksmith {
                tokio::time::timeout(deadline, blacksmith(owner))
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            } else {
                Check::Off
            }
        }
    );
    (
        Checks {
            at: now,
            github,
            blacksmith,
        },
        usage,
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn blacksmith_uses_only_a_read_only_command_and_requires_a_successful_reply() {
        use std::fs;
        let home = std::env::temp_dir().join(format!(
            "mr-pool-{}",
            minirunner_core::manifest::generate_state().unwrap()
        ));
        let bin = home.join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        let cli = bin.join("blacksmith");
        fs::write(
            &cli,
            r#"#!/bin/sh
set -eu
test "$PWD" = /
test "$BLACKSMITH_DISABLE_AUTO_UPDATE" = 1
test "$*" = 'usage limits --group runners --format json --org acme'
cat "$HOME/response"
test ! -f "$HOME/missing-login"
"#,
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let response = home.join("response");
        fs::write(&response, r#"{"org":"acme","limits":[{"group":"runners","set":true,"enforced":true,"limit_usd":0,"usage_count":1,"usage":[{"member":null,"spent_usd":0,"blocked":false}]}]}"#).unwrap();
        assert_eq!(
            blacksmith_for_home(home.clone(), "acme").await,
            Some(Check::Ready)
        );
        fs::write(home.join("missing-login"), []).unwrap();
        assert_eq!(blacksmith_for_home(home.clone(), "acme").await, None);
        fs::remove_file(home.join("missing-login")).unwrap();
        fs::write(&response, b"login required").unwrap();
        assert_eq!(blacksmith_for_home(home.clone(), "acme").await, None);
        assert_eq!(blacksmith_for_home(home.clone(), "../acme").await, None);
        fs::remove_dir_all(home).unwrap();
    }
}
