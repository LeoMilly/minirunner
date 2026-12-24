//! Use the user's GitHub CLI session. Never request a PAT or upload a runner key.
//! The journal holds only public identifiers, including an in-flight name, so a
//! retry after a crash reuses the same registration names.
mod groups;
mod queue;
pub use queue::QueuePoller;

// Explicitly unlock on every return, even if a concurrent process spawn
// still holds a copy of this file descriptor until exec.
struct RegistrationLock(fs::File);
impl Drop for RegistrationLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

use super::{
    repository, valid_journal, validate_count, Additional, Binding, Identity, Registrations,
    Review, Selection, Sharing,
};
use crate::config::{Config, LinuxRuntime};
use crate::runner::{docker_args, docker_command, resolve_tool, DEFAULT_RUNNER_IMAGE};
use serde::Deserialize;
use std::{fs, path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use zeroize::Zeroizing;

const SIGN_IN: &str = "Check access to this private repository. Install GitHub CLI and run gh auth login for github.com.";
const REGISTRATION: &str = "Could not register a runner. Check Docker, repository admin access and your GitHub Actions policy. Retry to continue.";
const STORAGE: &str = "Cannot verify the saved runner in Docker. Check the selected runtime and its identity volumes.";
pub(crate) const VOLUME_LABEL: &str = "com.minirunner.fixed-repository";

// config.sh accepts ACTIONS_RUNNER_INPUT_TOKEN. Set it only inside this temporary
// container, after startup, so neither process arguments nor inspect expose it.
// Only the unprivileged listener will run jobs, in a separate container.
const CONFIGURE: &str = r#"
umask 077
IFS= read -r ACTIONS_RUNNER_INPUT_TOKEN
export ACTIONS_RUNNER_INPUT_TOKEN RUNNER_ALLOW_RUNASROOT=1
args=(--unattended --url "$1" --name "$2" --work _work)
if [[ -n "$3" ]]; then args+=(--runnergroup "$3"); fi
./config.sh "${args[@]}" >/dev/null 2>&1
unset ACTIONS_RUNNER_INPUT_TOKEN
for file in .credentials .credentials_rsaparams .runner; do
  install -o runner -g runner -m 600 "$file" "/identity/$file"
done
cat .runner
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub id: u64,
    pub name: String,
    pub default_branch: String,
}

#[derive(Deserialize)]
struct Metadata {
    id: u64,
    full_name: String,
    default_branch: String,
    private: bool,
    visibility: String,
    archived: bool,
    disabled: bool,
    permissions: Option<Permissions>,
}

#[derive(Deserialize)]
struct Permissions {
    admin: bool,
}

fn check_metadata(name: &str, bytes: &[u8]) -> Result<Repository, String> {
    let repo: Metadata = serde_json::from_slice(bytes).map_err(|_| SIGN_IN)?;
    repo.checked(Some(name))
}

impl Metadata {
    fn checked(self, expected: Option<&str>) -> Result<Repository, String> {
        if self.id == 0
            || expected.is_some_and(|name| !self.full_name.eq_ignore_ascii_case(name))
            || repository(&self.full_name).as_ref() != Ok(&self.full_name)
        {
            return Err("The repository has moved. Check its current owner and name.".into());
        }
        if !self.private || self.visibility != "private" || self.archived || self.disabled {
            return Err("Fixed runners require an active private repository.".into());
        }
        if expected.is_some() && !self.permissions.is_some_and(|p| p.admin) {
            return Err(
                "Sign in with a repository administrator account using gh auth login.".into(),
            );
        }
        Ok(Repository {
            id: self.id,
            name: self.full_name,
            default_branch: self.default_branch,
        })
    }
}

impl<'a> From<&'a Repository> for Binding<'a> {
    fn from(repo: &'a Repository) -> Self {
        Self {
            id: repo.id,
            name: &repo.name,
            slots: &[],
            group: None,
        }
    }
}

impl Binding<'_> {
    fn api(self) -> String {
        let prefix = if self.group.is_some() {
            "orgs"
        } else {
            "repos"
        };
        format!("{prefix}/{}/actions/runners", self.name)
    }
}

#[derive(Clone)]
struct Tools {
    gh: String,
    docker: String,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            gh: resolve_tool("gh"),
            docker: resolve_tool("docker"),
        }
    }
}

// Stdout may contain a token. Never attach stdout or stderr to an error.
async fn run(
    mut cmd: Command,
    input: Option<&str>,
    seconds: u64,
    error: &str,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let operation = async {
        let mut child = cmd
            .kill_on_drop(true)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| error)?;
        if let Some(value) = input {
            let mut stdin = child.stdin.take().ok_or(error)?;
            stdin.write_all(value.as_bytes()).await.map_err(|_| error)?;
            stdin.write_all(b"\n").await.map_err(|_| error)?;
        }
        let out = child.wait_with_output().await.map_err(|_| error)?;
        let bytes = Zeroizing::new(out.stdout);
        out.status.success().then_some(bytes).ok_or(error)
    };
    timeout(Duration::from_secs(seconds), operation)
        .await
        .map_err(|_| error)?
        .map_err(str::to_owned)
}

impl Tools {
    async fn api(&self, path: &str, post: bool) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut cmd = Command::new(&self.gh);
        cmd.env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env_remove("GH_DEBUG")
            .args([
                "api",
                "--hostname",
                "github.com",
                "--method",
                if post { "POST" } else { "GET" },
                path,
            ]);
        run(cmd, None, 20, if post { REGISTRATION } else { SIGN_IN }).await
    }

    async fn inspect(&self, input: &str) -> Result<Repository, String> {
        let name = repository(input)?;
        let data = self.api(&format!("repos/{name}"), false).await?;
        check_metadata(&name, &data)
    }

    fn docker(&self, runtime: LinuxRuntime, args: &[&str]) -> Command {
        let mut cmd = docker_command(&self.docker);
        cmd.args(docker_args(runtime, args));
        cmd.into()
    }

    async fn existing(
        &self,
        repo: Binding<'_>,
        slot: &Identity,
        offline: bool,
    ) -> Result<Option<u64>, String> {
        #[derive(Deserialize)]
        struct Entry {
            id: u64,
            name: String,
            status: String,
            busy: bool,
        }
        #[derive(Deserialize)]
        struct Runners {
            total_count: usize,
            runners: Vec<Entry>,
        }
        let name = slot.name();
        let path = format!("{}?name={name}", repo.api());
        let data = self.api(&path, false).await?;
        let list: Runners = serde_json::from_slice(&data).map_err(|_| SIGN_IN)?;
        match list.runners.as_slice() {
            [] if list.total_count == 0 => Ok(None),
            [r] if list.total_count == 1
                && r.name == name
                && r.id != 0
                && (slot.runner_id == 0 || slot.runner_id == r.id) =>
            {
                if offline && (r.busy || r.status != "offline") {
                    return Err(format!(
                        "Wait for {name} to go offline in GitHub before changing fixed runners."
                    ));
                }
                Ok(Some(r.id))
            }
            _ => Err(format!(
                "The GitHub registration for {name} changed. Check Actions → Runners."
            )),
        }
    }

    async fn identity(
        &self,
        repo: Binding<'_>,
        slot: &Identity,
        runtime: LinuxRuntime,
        platform: &str,
        existing: Option<u64>,
    ) -> Result<u64, String> {
        let volume = slot.volume();
        let name = slot.name();
        let url = format!("https://github.com/{}", repo.name);
        let label = format!("{VOLUME_LABEL}={}", repo.storage_id());
        if existing.is_none() {
            run(
                self.docker(runtime, &["volume", "create", "--label", &label, &volume]),
                None,
                20,
                STORAGE,
            )
            .await?;
        }
        let labelled = run(
            self.docker(
                runtime,
                &[
                    "volume",
                    "inspect",
                    "--format",
                    &format!(r#"{{{{index .Labels "{VOLUME_LABEL}"}}}}"#),
                    &volume,
                ],
            ),
            None,
            20,
            STORAGE,
        )
        .await?;
        if String::from_utf8_lossy(&labelled).trim() != repo.storage_id() {
            return Err(STORAGE.into());
        }
        let mount = format!("type=volume,source={volume},target=/identity");
        let data = if existing.is_some() {
            let check =
                "cd /identity; test -s .credentials; test -s .credentials_rsaparams; cat .runner";
            let cmd = self.docker(
                runtime,
                &[
                    "run",
                    "--rm",
                    "--network",
                    "none",
                    "--platform",
                    platform,
                    "--mount",
                    &format!("{mount},readonly"),
                    "--entrypoint",
                    "/bin/bash",
                    DEFAULT_RUNNER_IMAGE,
                    "-euc",
                    check,
                ],
            );
            run(cmd, None, 120, STORAGE).await?
        } else {
            #[derive(Deserialize)]
            struct Token<'a> {
                token: &'a str,
            }
            let path = format!("{}/registration-token", repo.api());
            let raw = self.api(&path, true).await?;
            let Token { token } = serde_json::from_slice(&raw).map_err(|_| REGISTRATION)?;
            if token.is_empty() || token.bytes().any(|b| !b.is_ascii_graphic()) {
                return Err(REGISTRATION.into());
            }
            let cmd = self.docker(
                runtime,
                &[
                    "run",
                    "--rm",
                    "-i",
                    "--user",
                    "0",
                    "--platform",
                    platform,
                    "--mount",
                    &mount,
                    "--entrypoint",
                    "/bin/bash",
                    DEFAULT_RUNNER_IMAGE,
                    "-euc",
                    CONFIGURE,
                    "register",
                    &url,
                    &name,
                    repo.group.map_or("", |g| &g.name),
                ],
            );
            run(cmd, Some(token), 300, REGISTRATION).await?
        };
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Settings {
            agent_id: u64,
            agent_name: String,
            #[serde(rename = "gitHubUrl", alias = "githubUrl")]
            github_url: String,
            #[serde(default)]
            ephemeral: bool,
        }
        let settings: Settings = serde_json::from_slice(&data).map_err(|_| STORAGE)?;
        if settings.agent_id == 0
            || settings.agent_name != name
            || settings.ephemeral
            || !settings
                .github_url
                .trim_end_matches('/')
                .eq_ignore_ascii_case(&url)
            || existing.is_some_and(|id| id != settings.agent_id)
        {
            return Err(STORAGE.into());
        }
        Ok(settings.agent_id)
    }

    async fn register(
        &self,
        root: &Path,
        base: &Config,
        reviewed: &Review,
        runtime: LinuxRuntime,
        count: u32,
    ) -> Result<Registrations, String> {
        validate_count(count)?;
        let journal = root.join("fixed");
        fs::create_dir_all(&journal).map_err(|e| e.to_string())?;
        let lock = fs::File::create(journal.join(".lock")).map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another runner registration is in progress.")?;
        let _lock = RegistrationLock(lock);
        let selection = reviewed.selection();
        let checked = self.review(&selection).await?;
        if &checked != reviewed {
            return Err(
                "The repositories or runner group changed. Review the connection again.".into(),
            );
        }
        let (repository_id, slots, sharing) = if let Some(group) = &checked.group {
            let target = Binding {
                name: &group.owner,
                id: group.organization_id,
                slots: &[],
                group: Some(group),
            };
            let slots = self
                .provision(&journal, base, target, runtime, count as usize)
                .await?;
            self.check_membership(group, &slots).await?;
            (
                target.id,
                slots,
                Some(Sharing::Organization {
                    group: group.clone(),
                    repositories: checked.approved(),
                }),
            )
        } else {
            let mut repos = checked.repositories.iter();
            let primary = repos.next().ok_or(SIGN_IN)?;
            let slots = self
                .provision(&journal, base, primary.into(), runtime, count as usize)
                .await?;
            let mut others = Vec::new();
            for repo in repos {
                let slots = self
                    .provision(&journal, base, repo.into(), runtime, count as usize)
                    .await?;
                others.push(Additional {
                    repository: repo.into(),
                    slots,
                });
            }
            (
                primary.id,
                slots,
                (!others.is_empty()).then_some(Sharing::Repositories { others }),
            )
        };
        if sharing.is_some() && self.review(&selection).await? != checked {
            return Err(
                "The approved repositories changed during registration. Review setup again.".into(),
            );
        }
        let saved = Registrations {
            repository_id,
            slots,
            sharing,
        };
        saved.valid().then_some(saved).ok_or_else(|| STORAGE.into())
    }

    async fn provision(
        &self,
        journal: &Path,
        base: &Config,
        repo: Binding<'_>,
        runtime: LinuxRuntime,
        count: usize,
    ) -> Result<Vec<Identity>, String> {
        let path = journal.join(format!("{}-{}.json", repo.storage_id(), runtime.as_str()));
        let current = super::bindings(&base.github)
            .into_iter()
            .find(|b| b.storage_id() == repo.storage_id() && base.runners.linux_runtime == runtime)
            .map_or(&[][..], |b| b.slots);
        let mut slots: Vec<Identity> = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| STORAGE)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => current.to_vec(),
            Err(_) => return Err(STORAGE.into()),
        };
        if !valid_journal(&slots)
            || slots.len() < current.len()
            || current.iter().zip(&slots).any(|(a, b)| a.key != b.key)
        {
            return Err(STORAGE.into());
        }
        // Shrinking keeps these identities offline, never silently abandoning a
        // still-running listener. The full journal remains available for growth.
        for slot in slots.iter().take(current.len()).skip(count) {
            self.existing(repo, slot, true).await?;
        }
        let save = |slots: &[Identity]| -> Result<(), String> {
            let temp = path.with_extension("tmp");
            fs::write(&temp, serde_json::to_vec(slots).map_err(|_| STORAGE)?)
                .map_err(|_| STORAGE)?;
            fs::rename(temp, &path).map_err(|_| STORAGE.into())
        };
        for index in 0..count {
            if index == slots.len() {
                slots.push(Identity {
                    key: crate::manifest::generate_state().map_err(|e| e.to_string())?,
                    runner_id: 0,
                });
                save(&slots)?;
            }
            let existing = self.existing(repo, &slots[index], true).await?;
            let id = self
                .identity(
                    repo,
                    &slots[index],
                    runtime,
                    &base.runners.container_platform,
                    existing,
                )
                .await?;
            slots[index].runner_id = id;
            if !valid_journal(&slots) {
                return Err(STORAGE.into());
            }
            save(&slots)?;
        }
        slots.truncate(count);
        Ok(slots)
    }

    async fn verify_access(&self, config: &Config) -> Result<(), String> {
        let g = &config.github;
        let saved = g.fixed.as_ref().filter(|r| r.valid()).ok_or(STORAGE)?;
        let selection = Selection::saved(g).ok_or(STORAGE)?;
        let review = self.review(&selection).await?;
        if !review.matches(g) {
            return Err("The repositories or runner group changed. Review setup again.".into());
        }
        if let Some(group) = &review.group {
            return self.check_membership(group, &saved.slots).await;
        }
        for binding in super::bindings(g) {
            // With several repositories, one list query per repository avoids
            // spending an API request per slot. Keep the single-target check
            // compatible with installations that have many unrelated runners.
            if saved.per_repository() {
                self.check_repository_runners(binding).await?;
            } else {
                let mut checks = tokio::task::JoinSet::new();
                for slot in binding.slots {
                    let (tools, repo, slot) =
                        (self.clone(), review.repositories[0].clone(), slot.clone());
                    checks.spawn(async move { tools.existing((&repo).into(), &slot, false).await });
                }
                while let Some(result) = checks.join_next().await {
                    if result.map_err(|_| SIGN_IN)??.is_none() {
                        return Err("A fixed runner was removed from GitHub. Reopen setup to register it again.".into());
                    }
                }
            }
        }
        Ok(())
    }
}

pub async fn inspect_selection(selection: &Selection) -> Result<Review, String> {
    Tools::default().review(selection).await
}

pub async fn inspect(input: &str) -> Result<Repository, String> {
    Tools::default().inspect(input).await
}

pub async fn register(
    root: &Path,
    base: &Config,
    reviewed: &Review,
    runtime: LinuxRuntime,
    count: u32,
) -> Result<Registrations, String> {
    Tools::default()
        .register(root, base, reviewed, runtime, count)
        .await
}

/// A saved registration alone does not prove the repository is still private.
pub async fn verify_access(config: &Config) -> Result<(), String> {
    Tools::default().verify_access(config).await
}

pub async fn latest_check(repo: &Repository) -> Result<Option<crate::github::CheckRun>, String> {
    let name = repository(&repo.name)?;
    let path = format!("repos/{name}/actions/workflows/minirunner.yml/runs?per_page=1");
    let raw = Tools::default().api(&path, false).await?;
    let data = serde_json::from_slice(&raw).map_err(|_| "Cannot read the latest check.")?;
    crate::github::parse_latest_check(&data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
