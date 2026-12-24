//! Confirm that a non-public default group cannot include internal repositories.
use serde_json::Value;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

fn same_owner(org: &Value, login: &str) -> bool {
    org["login"]
        .as_str()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(login))
}

pub(super) async fn verified_free(org: &Value, login: &str, allow_cli: bool) -> bool {
    if !crate::config::is_github_login(login) || !same_owner(org, login) {
        return false;
    }
    if !org["plan"]["name"].is_null() {
        return org["plan"]["name"] == "free";
    }
    // A runner-only token may omit the plan. Never override an explicit plan
    // or rely on the login alone across the two independent API requests.
    let Some(id) = org["id"].as_u64().filter(|id| *id > 0) else {
        return false;
    };
    if !allow_cli {
        return false;
    }
    let Some(gh) = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/usr/bin/gh"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
    else {
        return false;
    };
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    // gh performs its own authentication. The supervisor exchanges no credentials
    // with the CLI and only receives the public identity and the plan name.
    let mut command = Command::new(gh);
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .current_dir("/")
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            &format!("orgs/{login}"),
            "--jq",
            "{id,login,plan:.plan.name}",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let Ok(Ok(output)) = tokio::time::timeout(Duration::from_secs(10), command.output()).await
    else {
        return false;
    };
    output.status.success() && cli_matches(&output.stdout, login, id)
}

fn cli_matches(bytes: &[u8], login: &str, id: u64) -> bool {
    let Ok(result) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    result["id"] == id && same_owner(&result, login) && result["plan"] == "free"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn cli_is_opt_in_and_never_overrides_incompatible_evidence() {
        let org = json!({"id":42,"login":"acme"});
        assert!(!verified_free(&org, "acme", false).await);
        assert!(!verified_free(&org, "another", true).await);
        assert!(!verified_free(&json!({"login":"acme"}), "acme", true).await);
        let enterprise = json!({"id":42,"login":"acme","plan":{"name":"enterprise"}});
        assert!(!verified_free(&enterprise, "acme", true).await);
        let invalid = json!({"id":42,"login":"acme?extra=1"});
        assert!(!verified_free(&invalid, "acme?extra=1", true).await);
    }

    #[test]
    fn cli_evidence_requires_id_name_and_free_plan() {
        let ok = br#"{"login":"Acme","id":42,"plan":"free"}"#;
        assert!(cli_matches(ok, "acme", 42));
        assert!(!cli_matches(ok, "acme", 43));
        assert!(!cli_matches(ok, "another", 42));
        for body in [
            r#"{"login":"acme","id":42,"plan":null}"#,
            r#"{"login":"acme","id":42,"plan":"enterprise"}"#,
            r#"{"login":"acme","plan":"free"}"#,
            "not json",
        ] {
            assert!(!cli_matches(body.as_bytes(), "acme", 42));
        }
    }
}
