//! One distributor-owned GitHub App, installed independently by each account.
//! The user's token is never sent to the distributor. The local selection is
//! stored next to the token so a wider installation cannot silently add jobs.
use super::super::Verified;
use super::*;
use crate::config::{github_target_error, is_github_login, FreePool, Scope};
use std::collections::HashSet;

pub(super) const NOT_PUBLIC: &str = "Check the public GitHub App link with the publisher.";
pub(super) const STALE: &str =
    "Installation or repository access changed. Refresh and select again.";
pub(super) const EMPTY: &str = "Choose a private repository to run on this Mac.";

/// The publisher must enable device flow and review the fields on GitHub.
pub fn registration(owner: Option<&str>) -> Result<String, String> {
    match owner {
        Some(input) => {
            let Owner::Organization(owner) = Owner::organization(input)? else {
                unreachable!()
            };
            super::registration_url(Some(&owner), true)
        }
        None => super::registration_url(None, true),
    }
}

/// Pin both identifiers in a distributed build, so a renamed/deleted App's
/// former slug cannot silently redirect sign-in to another publisher.
pub fn preset() -> Option<&'static str> {
    let value = option_env!("MINIRUNNER_PUBLIC_APP")?;
    App::parse(value).ok()?.client.map(|_| value)
}

fn permissions() -> Value {
    super::super::pool_permissions(false, Some(FreePool::for_owner(true)))
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
struct Account {
    login: String,
    organization: bool,
    owner_id: u64,
    installation: u64,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
struct Repository {
    id: u64,
    name: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Grant {
    account: Account,
    repositories: Vec<Repository>,
}

impl Grant {
    fn plan(&self) -> Result<Plan, String> {
        let plan = Plan {
            organization: self.account.organization,
            repositories: self.repositories.iter().map(|r| r.name.clone()).collect(),
            github_auto: false,
            free_pool: Some(FreePool::for_owner(self.account.organization)),
            hybrid: false,
            publish: false,
            billing: false,
            blacksmith: false,
        };
        plan.validate()?;
        if !plan.owner().eq_ignore_ascii_case(&self.account.login) {
            return Err(WRONG_APP.into());
        }
        Ok(plan)
    }
    pub(super) fn matches(&self, g: &GithubConfig) -> bool {
        g.installation_id == self.account.installation.to_string()
            && g.app_organization == Some(self.account.organization)
            && g.scope == Scope::Repo
            && g.private_repos_only
            && g.repositories.first() == Some(&g.target)
            && g.repositories
                .iter()
                .eq(self.repositories.iter().map(|r| &r.name))
    }
    pub(super) async fn verify(&self, api: &dyn Api, s: &Session) -> Result<(u64, Plan), String> {
        let plan = self.plan()?;
        let (_, accounts) = accounts(api, s).await?;
        if !accounts.contains(&self.account) {
            return Err(STALE.into());
        }
        let accessible = repositories(api, s, &self.account).await?;
        let ids = accessible
            .iter()
            .map(|r| (r.id, r.name.as_str()))
            .collect::<HashSet<_>>();
        if !self
            .repositories
            .iter()
            .all(|r| ids.contains(&(r.id, r.name.as_str())))
        {
            return Err(STALE.into());
        }
        Ok((self.account.installation, plan))
    }
}

pub(super) async fn recheck(
    api: &dyn Api,
    s: &Session,
    grant: &Grant,
    selection: Selection<'_>,
    candidate: &Candidate,
) -> Result<(u64, Plan), String> {
    let plan = grant.plan()?;
    let matches = match selection {
        Selection::Exact(p) => p == &plan,
        Selection::GitHub(reg) => {
            let owner = match &reg.owner {
                Owner::Personal => !plan.organization,
                Owner::Organization(name) => {
                    plan.organization && name.eq_ignore_ascii_case(plan.owner())
                }
            };
            owner && !reg.github_auto && reg.free_pool == plan.free_pool
        }
    };
    if !matches
        || candidate.installation_id.as_deref() != Some(&grant.account.installation.to_string())
    {
        return Err(WRONG_APP.into());
    }
    grant.verify(api, s).await
}

fn parse_account(inst: &Value, s: &Session, login: &str) -> Option<Account> {
    let account = &inst["account"];
    let name = account["login"].as_str().filter(|n| is_github_login(n))?;
    let owner_id = account["id"].as_u64().filter(|n| *n > 0)?;
    let organization = match account["type"].as_str()? {
        "Organization" => true,
        "User" if s.user == owner_id && name.eq_ignore_ascii_case(login) => false,
        _ => return None,
    };
    let mut required = permissions();
    // GitHub may omit organization permissions from a personal installation.
    if !organization
        && inst["permissions"]
            .get("organization_administration")
            .is_none()
    {
        required
            .as_object_mut()?
            .remove("organization_administration");
    }
    if inst["app_id"] != s.app
        || inst["app_slug"] != s.slug
        || inst.get("suspended_at") != Some(&Value::Null)
        || inst["repository_selection"] != "selected"
        || inst["permissions"] != required
    {
        return None;
    }
    Some(Account {
        login: name.to_owned(),
        organization,
        owner_id,
        installation: inst["id"].as_u64().filter(|n| *n > 0)?,
    })
}

async fn accounts(api: &dyn Api, s: &Session) -> Result<(String, Vec<Account>), String> {
    if s.expires <= now_unix() + 60 {
        return Err(EXPIRED.into());
    }
    let user = api.request("/user", &s.token, false).await?;
    let login = user["login"]
        .as_str()
        .filter(|n| is_github_login(n))
        .ok_or(WRONG_APP)?;
    let meta = api
        .request(&format!("/apps/{}", s.slug), &s.token, false)
        .await?;
    if user["id"] != s.user
        || meta["id"] != s.app
        || meta["slug"] != s.slug
        || meta["client_id"] != s.client
        || meta["permissions"] != permissions()
    {
        return Err(WRONG_APP.into());
    }
    let entries = collection(api, &s.token, "/user/installations", "installations").await?;
    let mut ids = HashSet::new();
    let mut owners = HashSet::new();
    let mut accounts = Vec::new();
    for a in entries
        .iter()
        .filter_map(|entry| parse_account(entry, s, login))
    {
        if !ids.insert(a.installation) || !owners.insert(a.login.to_ascii_lowercase()) {
            return Err(STALE.into());
        }
        accounts.push(a);
    }
    accounts.sort_by_key(|a| (a.organization, a.login.to_ascii_lowercase()));
    Ok((login.to_owned(), accounts))
}

fn private(repo: &Value) -> bool {
    repo["private"] == true
        && repo["visibility"] == "private"
        && repo["archived"] == false
        && repo["disabled"] != true
}

async fn repositories(
    api: &dyn Api,
    s: &Session,
    account: &Account,
) -> Result<Vec<Repository>, String> {
    let path = format!("/user/installations/{}/repositories", account.installation);
    let records = collection(api, &s.token, &path, "repositories").await?;
    let mut repos = Vec::new();
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for repo in records {
        if !private(&repo) {
            continue;
        }
        let name = repo["full_name"].as_str().ok_or(STALE)?;
        let id = repo["id"].as_u64().filter(|n| *n > 0).ok_or(STALE)?;
        if name.trim() != name
            || github_target_error(Scope::Repo, name).is_some()
            || !name
                .split_once('/')
                .is_some_and(|(o, _)| o.eq_ignore_ascii_case(&account.login))
            || repo["owner"]
                .get("id")
                .is_some_and(|v| *v != account.owner_id)
            || !ids.insert(id)
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err(STALE.into());
        }
        let admin = match repo["permissions"]["admin"].as_bool() {
            Some(admin) => admin,
            None => {
                let detail = api
                    .request(&format!("/repos/{name}"), &s.token, false)
                    .await?;
                detail["id"] == id
                    && detail["full_name"] == name
                    && detail["owner"]
                        .get("id")
                        .is_none_or(|v| *v == account.owner_id)
                    && private(&detail)
                    && detail["permissions"]["admin"] == true
            }
        };
        if admin {
            repos.push(Repository {
                id,
                name: name.to_owned(),
            });
        }
    }
    repos.sort_by_key(|r| r.name.to_ascii_lowercase());
    Ok(repos)
}

/// An unfinished sign-in. No token is exposed to the UI or written to disk.
/// Only the non-secret list is used by the picker.
pub struct Connection {
    session: Session,
    accounts: Vec<Account>,
    repos: Vec<Repository>,
    choices: Choices,
}

#[derive(Clone, Default)]
pub struct Choices {
    pub login: String,
    pub accounts: Vec<(String, bool)>,
    pub selected: Option<usize>,
    pub repositories: Vec<String>,
}

fn run<T>(future: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start GitHub sign-in.")?
        .block_on(future)
}

pub fn login(
    app: &App,
    cancel: &AtomicBool,
    show: impl FnOnce(String),
) -> Result<Connection, String> {
    run(begin(&client()?, app, cancel, show))
}

async fn begin(
    api: &dyn DeviceApi,
    app: &App,
    cancel: &AtomicBool,
    show: impl FnOnce(String),
) -> Result<Connection, String> {
    let (app_id, id) = resolve(api, app).await?;
    if app.expected_id.is_some_and(|id| id != app_id) {
        return Err(WRONG_APP.into());
    }
    let resolved = App {
        client: Some(id),
        ..app.clone()
    };
    let session = start_session(api, &resolved, &permissions(), cancel, show).await?;
    if session.app != app_id {
        return Err(WRONG_APP.into());
    }
    let mut connection = Connection {
        session,
        accounts: Vec::new(),
        repos: Vec::new(),
        choices: Choices::default(),
    };
    connection.reload(api).await?;
    Ok(connection)
}

/// Resolve the registered App into the exact public value used for releases.
/// GitHub does not expose the Device Flow toggle here. Test an actual sign-in
/// before distributing the first build.
pub fn profile(input: &str) -> Result<String, String> {
    let app = App::parse(input)?;
    let (_, id) = run(resolve(&client()?, &app))?;
    Ok(format!("{}@{id}", app.slug))
}

async fn resolve(api: &dyn DeviceApi, app: &App) -> Result<(u64, String), String> {
    // Resolve the public slug without credentials, including in pinned builds.
    let meta = api.public_app(&app.slug).await.map_err(|e| {
        if e == PRIVATE_APP {
            NOT_PUBLIC.to_string()
        } else {
            e
        }
    })?;
    let id = meta["client_id"]
        .as_str()
        .filter(|id| client_id(id))
        .ok_or(NOT_PUBLIC)?;
    let app_id = meta["id"].as_u64().filter(|n| *n > 0).ok_or(NOT_PUBLIC)?;
    if meta["slug"] != app.slug
        || meta["permissions"] != permissions()
        || app.client.as_ref().is_some_and(|pin| pin != id)
    {
        return Err(WRONG_APP.into());
    }
    Ok((app_id, id.to_owned()))
}

impl Connection {
    pub fn choices(&self) -> &Choices {
        &self.choices
    }
    pub fn refresh(&mut self) -> Result<(), String> {
        run(self.reload(&client()?))
    }
    pub fn select(&mut self, index: usize) -> Result<(), String> {
        run(self.load_account(&client()?, index))
    }
    pub fn confirm(&mut self, indices: &[usize]) -> Result<Verified, String> {
        run(self.verify(&client()?, indices))
    }
    async fn reload(&mut self, api: &dyn Api) -> Result<(), String> {
        let (login, accounts) = accounts(api, &self.session).await?;
        // Commit account and repository changes together. A failed refresh
        // must not reinterpret indices from the list still shown by the UI.
        let selected = (accounts.len() == 1).then_some(0);
        let repos = if let Some(index) = selected {
            repositories(api, &self.session, &accounts[index]).await?
        } else {
            Vec::new()
        };
        self.choices = Choices {
            login,
            accounts: accounts
                .iter()
                .map(|a| (a.login.clone(), a.organization))
                .collect(),
            selected,
            repositories: repos.iter().map(|r| r.name.clone()).collect(),
        };
        self.accounts = accounts;
        self.repos = repos;
        Ok(())
    }
    async fn load_account(&mut self, api: &dyn Api, index: usize) -> Result<(), String> {
        let a = self.accounts.get(index).ok_or(STALE)?;
        self.repos = repositories(api, &self.session, a).await?;
        self.choices.selected = Some(index);
        self.choices.repositories = self.repos.iter().map(|r| r.name.clone()).collect();
        Ok(())
    }
    async fn verify(&mut self, api: &dyn Api, indices: &[usize]) -> Result<Verified, String> {
        if indices.is_empty() {
            return Err(EMPTY.into());
        }
        let account = self
            .accounts
            .get(self.choices.selected.ok_or(STALE)?)
            .ok_or(STALE)?
            .clone();
        let repositories = indices
            .iter()
            .map(|i| self.repos.get(*i).cloned().ok_or(STALE))
            .collect::<Result<Vec<_>, _>>()?;
        let grant = Grant {
            account,
            repositories,
        };
        let (installation, plan) = grant.verify(api, &self.session).await?;
        self.session.grant = Some(grant);
        let candidate = self.session.candidate(Some(installation.to_string()));
        self.session.grant = None;
        Ok(Verified {
            plan,
            installation,
            candidate: candidate?,
            checked: Instant::now(),
        })
    }
}

#[cfg(test)]
mod tests;
