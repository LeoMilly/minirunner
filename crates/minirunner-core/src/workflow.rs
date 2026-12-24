//! One source for the Mac app and CLI. The smoke workflow never checks out
//! or executes the contents of a repository. GitHub performs the commit.
use crate::config::{github_target_error, Scope};
use crate::Config;

pub const PATH: &str = ".github/workflows/minirunner.yml";
pub const ROUTER_PATH: &str = ".github/workflows/choose-runner.yml";
pub const AUTO: &str = include_str!("../../../.github/workflows/choose-runner.yml");
pub const AUTO_CALLER: &str = include_str!("../../../examples/github-auto.yml");
pub const AUTO_MATRIX: &str = include_str!("../../../examples/github-auto-matrix.yml");
const DEFAULT_LABEL: &str = "minirunner-linux";
pub const POOL_LINE: &str = "runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}";

pub fn runs_on(config: &Config) -> String {
    if let Some(policy) = config.router.free_pool {
        return if policy.hosted() {
            POOL_LINE
        } else {
            "runs-on: self-hosted"
        }
        .to_owned();
    }
    let label = config.local_label();
    // Quote even valid labels such as "on", "true" and "123" in generated YAML.
    if label == DEFAULT_LABEL || config.is_fixed() {
        format!("runs-on: {label}")
    } else {
        format!("runs-on: \"{label}\"")
    }
}

pub fn auto_router(config: &Config) -> String {
    AUTO.replace(DEFAULT_LABEL, &config.local_label())
}

/// A self-contained workflow. Select once per run so parallel shards share a
/// single sample, without requiring a reusable workflow or a remote service.
pub fn starter(config: &Config, automatic: bool) -> String {
    let mut yaml = format!(
        "name: MiniRunner check\n\non:\n  push:\n    paths: ['{PATH}']\n  workflow_dispatch:\n"
    );
    if automatic {
        yaml.push_str(
            "    inputs:
      job_count:
        description: Number of independent test jobs (1–256)
        type: number
        default: 1
        required: true
",
        );
    }
    yaml.push_str("\npermissions: {}\n\njobs:\n");
    if automatic {
        let router = auto_router(config);
        let (_, jobs) = router.split_once("\njobs:\n").expect("Auto workflow jobs");
        yaml.push_str("  # GitHub-hosted routing and overflow builds can incur charges.\n");
        yaml.push_str(&jobs.replace(
            "${{ inputs.job_count }}",
            "${{ github.event_name == 'push' && 1 || inputs.job_count }}",
        ));
        yaml.push_str(
            "  check:
    if: github.event.repository.private
    needs: route
    strategy:
      fail-fast: false
      matrix: ${{ fromJSON(needs.route.outputs.matrix) }}
    runs-on: ${{ matrix.runner }}
",
        );
    } else {
        yaml.push_str(&format!(
            "  check:\n    if: github.event.repository.private\n    {}\n",
            runs_on(config)
        ));
    }
    yaml.push_str(
        "    timeout-minutes: 5
    steps:
      - name: Identify the runner
        run: echo \"Running on $RUNNER_NAME ($RUNNER_OS / $RUNNER_ARCH)\"
",
    );
    yaml
}

pub fn actions_url(repo: &str) -> Option<String> {
    (repo.trim() == repo && github_target_error(Scope::Repo, repo).is_none())
        .then(|| format!("https://github.com/{repo}/actions"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Check { automatic: bool },
    Router,
}

impl Template {
    pub fn path(self) -> &'static str {
        match self {
            Self::Check { .. } => PATH,
            Self::Router => ROUTER_PATH,
        }
    }

    pub fn render(self, config: &Config) -> String {
        match self {
            Self::Check { automatic } => starter(config, automatic),
            Self::Router => auto_router(config),
        }
    }
}

pub fn editor_url(repo: &str, branch: &str, template: Template, contents: &str) -> Option<String> {
    actions_url(repo)?;
    if branch.is_empty() || branch == "." || branch == ".." || branch.chars().any(char::is_control)
    {
        return None;
    }
    let mut url = reqwest::Url::parse(&format!("https://github.com/{repo}/new/")).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(branch);
    url.query_pairs_mut()
        .append_pair("filename", template.path())
        .append_pair("value", contents);
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_is_private_manual_or_change_only_without_repository_code() {
        for automatic in [false, true] {
            let mut config = Config::default();
            config.providers[0].label = "custom-mac".into();
            let file = starter(&config, automatic);
            assert!(file.contains("workflow_dispatch:") && file.contains(PATH));
            assert!(file.contains("if: github.event.repository.private"));
            assert!(!file.contains("actions/checkout") && !file.contains("secrets."));
            assert!(file.contains("permissions: {}") && file.contains("custom-mac"));
            assert!(!file.contains(DEFAULT_LABEL));
            assert_eq!(file.contains("MINIRUNNER_CAPACITY"), automatic);
            assert_eq!(file.contains("needs.route.outputs.matrix"), automatic);
            assert_eq!(file.contains("ubuntu-slim"), automatic);
            assert!(!file.contains("workflow_call:"));
        }
    }

    #[test]
    fn editor_url_keeps_the_selected_repo_and_encodes_the_contents() {
        for repo in [
            "owner",
            "owner/..",
            "https://other.org",
            "acme/api?test",
            " x/y",
        ] {
            assert!(editor_url(repo, "main", Template::Router, "").is_none());
        }
        let yaml = starter(&Config::default(), true);
        let url = reqwest::Url::parse(
            &editor_url(
                "acme/api",
                "release/a&b",
                Template::Check { automatic: true },
                &yaml,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(url.host_str(), Some("github.com"));
        assert_eq!(url.path(), "/acme/api/new/release%2Fa&b");
        assert_eq!(url.query_pairs().count(), 2);
        assert_eq!(url.query_pairs().last().unwrap().1, yaml);
        assert_eq!(url.query_pairs().next().unwrap().1, PATH);
        let router = editor_url("acme/api", "main", Template::Router, AUTO).unwrap();
        assert_eq!(
            reqwest::Url::parse(&router)
                .unwrap()
                .query_pairs()
                .next()
                .unwrap()
                .1,
            ROUTER_PATH
        );
    }
}
