//! Reviewed, repository-scoped GitHub App onboarding. No runner APIs or secret writes during verification.
use crate::config::{github_target_error, AuthMode, Config, GithubConfig, Scope};
use crate::secrets::{SecretStore, ACCOUNT_APP_KEY};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub mod device;

/// In quick setup the user makes the repository selection once, on GitHub.
/// We still verify the whole installation and show it before enabling it.
#[derive(Clone, PartialEq, Eq)]
pub enum Owner {
    Personal,
    Organization(String),
}

impl Owner {
    pub fn organization(input: &str) -> Result<Self, String> {
        let login = input.trim();
        let login = login.strip_prefix("https://github.com/").unwrap_or(login);
        let login = login.strip_suffix('/').unwrap_or(login);
        if !crate::config::is_github_login(login) {
            return Err("Enter the organization login or its github.com URL.".into());
        }
        Ok(Self::Organization(login.to_owned()))
    }
}

#[derive(Clone)]
pub struct Registration {
    pub owner: Owner,
    pub github_auto: bool,
    pub free_pool: Option<crate::config::FreePool>,
}

impl Registration {
    pub fn permissions(&self) -> Value {
        pool_permissions(self.github_auto, self.free_pool)
    }
}

fn pool_permissions(variables: bool, pool: Option<crate::config::FreePool>) -> Value {
    let mut p = repository_permissions(variables || pool.is_some_and(|p| p.hosted()));
    if pool.is_some_and(|p| p.github) {
        p["organization_administration"] = json!("read");
    }
    p
}

/// GitHub accepts at most 500 repository names when narrowing a token.
pub(crate) const MAX_TOKEN_REPOSITORIES: usize = 500;
const TOO_MANY_REPOSITORIES: &str =
    "Select up to 500 repositories on GitHub for a repository-scoped installation token.";

fn repository_permissions(variables: bool) -> Value {
    let mut p = json!({"administration":"write","actions":"read","metadata":"read"});
    if variables {
        p["variables"] = json!("write");
    }
    p
}

#[derive(Clone, PartialEq, Eq)]
pub struct Plan {
    pub organization: bool,
    pub repositories: Vec<String>,
    pub github_auto: bool,
    pub free_pool: Option<crate::config::FreePool>,
    pub hybrid: bool,
    pub publish: bool,
    pub billing: bool,
    pub blacksmith: bool,
}
impl Plan {
    pub fn owner(&self) -> &str {
        self.repositories
            .first()
            .and_then(|r| r.split_once('/'))
            .map_or("", |p| p.0)
    }
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        if github_target_error(Scope::Org, self.owner()).is_some()
            || self.repositories.iter().any(|r| {
                r.trim() != r
                    || github_target_error(Scope::Repo, r).is_some()
                    || !r
                        .split('/')
                        .next()
                        .unwrap()
                        .eq_ignore_ascii_case(self.owner())
                    || !seen.insert(r.to_ascii_lowercase())
            })
        {
            return Err("Enter distinct owner/repo names for one owner.".into());
        }
        if self
            .free_pool
            .is_some_and(|p| self.github_auto || self.hybrid || (p.hosted() && !self.organization))
        {
            return Err("Check the self-hosted pool and organization settings.".into());
        }
        if (self.github_auto && self.hybrid)
            || (!self.hybrid && (self.billing || self.publish || self.blacksmith))
            || ((self.billing || self.blacksmith) && !self.organization)
        {
            return Err("Check Hybrid and organization settings.".into());
        }
        Ok(())
    }
    pub fn permissions(&self) -> Value {
        let mut p = pool_permissions(self.github_auto || self.publish, self.free_pool);
        if self.billing {
            p["organization_administration"] = json!("read")
        }
        p
    }
    fn needs_billing_access(&self) -> bool {
        self.billing || self.free_pool.is_some_and(|p| p.github)
    }

    /// Rebuild exactly the permission profile for the saved routing mode.
    pub(crate) fn from_config(config: &Config, organization: bool) -> Self {
        let r = &config.router;
        Self {
            organization,
            repositories: config.github.repositories.clone(),
            github_auto: r.github_auto,
            free_pool: r.free_pool,
            hybrid: r.enabled,
            publish: r.enabled && r.publish_state,
            billing: r.enabled && config.github.app_billing,
            blacksmith: r.enabled && r.blacksmith_enabled,
        }
    }

    fn matches_owner(&self, account: &Value) -> bool {
        account["login"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case(self.owner()))
            && account["type"]
                == if self.organization {
                    "Organization"
                } else {
                    "User"
                }
    }
}

pub fn numeric(s: &str) -> Result<u64, String> {
    s.parse::<u64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == s)
        .ok_or_else(|| "Enter positive numeric App and installation IDs.".into())
}

// Deliberately neither Debug nor serializable.
pub struct Key {
    secret: Zeroizing<String>,
    device_app: Option<Box<str>>,
    from_store: bool,
    device_public: bool,
}
impl Key {
    pub(crate) fn new(secret: Zeroizing<String>) -> Self {
        Self {
            secret,
            device_app: None,
            from_store: false,
            device_public: false,
        }
    }
    pub fn saved(store: &dyn SecretStore, g: &GithubConfig) -> Result<Self, String> {
        store
            .get(&account(g))
            .ok()
            .flatten()
            .map(|raw| Self {
                secret: Zeroizing::new(raw),
                device_app: g.device_app.as_deref().map(Into::into),
                from_store: true,
                device_public: g.device_public,
            })
            .ok_or_else(|| "Saved GitHub App credentials unavailable.".into())
    }
    /// Keep the private key inside its zeroizing wrapper on the runtime path too.
    pub async fn installation_token(
        &self,
        config: &Config,
        now: u64,
    ) -> Result<(String, u64), String> {
        if self.device_app.is_some()
            || config.github.device_app.is_some()
            || config.github.auth_mode != AuthMode::GithubApp
        {
            return Err("This connection does not use an App private key.".into());
        }
        numeric(&config.github.app_id)?;
        numeric(&config.github.installation_id)?;
        let jwt = Zeroizing::new(
            crate::github::mint_app_jwt(&config.github.app_id, &self.secret, now)
                .map_err(|err| err.to_string())?,
        );
        let transport =
            crate::github::ReqwestTransport::new("app-jwt").map_err(|err| err.to_string())?;
        crate::github::exchange_installation_token(&transport, config, &jwt)
            .await
            .map_err(|err| err.to_string())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        use nix::fcntl::OFlag;
        use std::os::unix::fs::OpenOptionsExt;
        const MAX: u64 = 65536;
        let error = "Choose one readable, unencrypted RSA PEM file (up to 64 KiB).";
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags((OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK).bits())
            .open(path)
            .map_err(|_| error)?;
        let meta = f.metadata().map_err(|_| error)?;
        if !meta.is_file() || meta.len() > MAX {
            return Err(error.into());
        }
        let mut pem = Zeroizing::new(String::with_capacity(MAX as usize + 1));
        if f.take(MAX + 1)
            .read_to_string(&mut pem)
            .map_err(|_| error)? as u64
            > MAX
            || pem.matches("-----BEGIN ").count() != 1
            || !["RSA PRIVATE KEY", "PRIVATE KEY"].iter().any(|tag| {
                pem.trim().starts_with(&format!("-----BEGIN {tag}-----"))
                    && pem.trim().ends_with(&format!("-----END {tag}-----"))
            })
            || jsonwebtoken::EncodingKey::from_rsa_pem(pem.as_bytes()).is_err()
        {
            return Err(error.into());
        }
        Ok(Self::new(pem))
    }
}

pub fn account(g: &GithubConfig) -> String {
    if g.device_app.is_some() {
        format!("github_app_device:{}", g.key_slot)
    } else if g.key_slot.is_empty() {
        ACCOUNT_APP_KEY.into()
    } else {
        format!("{ACCOUNT_APP_KEY}:{}", g.key_slot)
    }
}

pub struct Candidate {
    pub app_id: String,
    pub installation_id: Option<String>,
    pub key: Key,
}
pub struct Verified {
    plan: Plan,
    candidate: Candidate,
    installation: u64,
    checked: Instant,
}
impl Verified {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    pub fn ids(&self) -> (&str, String) {
        (&self.candidate.app_id, self.installation.to_string())
    }
    pub fn device_app(&self) -> Option<&str> {
        self.candidate.key.device_app.as_deref()
    }
    pub fn public_app(&self) -> bool {
        self.candidate.key.device_public
    }
    pub fn current(&self, plan: &Plan) -> bool {
        &self.plan == plan && self.checked.elapsed() < Duration::from_secs(300)
    }
    pub fn into_candidate(self) -> Candidate {
        self.candidate
    }

    /// Use only the verified scope. Draft fields in the UI are not authority to
    /// broaden the selection or to enable a hosted provider.
    pub fn apply(&self, config: &mut Config) -> Result<(), String> {
        let plan = self.plan();
        let (app, installation) = self.ids();
        if config.is_fixed() {
            config.router = Default::default();
            config.runners.min_idle = 1;
        }
        let g = &mut config.github;
        // A standby service is authorized per App installation. A new team or
        // a switch away from hosted routing needs a fresh opt-in.
        config.router.pool_standby &= g.app_id == app
            && g.installation_id == installation
            && plan.free_pool.is_some_and(|p| p.hosted());
        g.scope = Scope::Repo;
        g.auth_mode = AuthMode::GithubApp;
        g.fixed = None;
        g.target = plan.repositories[0].clone();
        g.repositories = plan.repositories.clone();
        g.weights.retain(|k, _| g.repositories.contains(k));
        g.app_id = app.into();
        g.device_app = self.device_app().map(str::to_owned);
        g.device_public = self.public_app();
        g.installation_id = installation;
        g.app_organization = Some(plan.organization);
        g.app_billing = plan.needs_billing_access();
        config.router.free_pool = plan.free_pool;
        config.router.github_auto = plan.github_auto;
        config.router.enabled = plan.hybrid;
        config.router.publish_state = plan.publish;
        config.router.blacksmith_enabled = plan.blacksmith;
        if !plan.blacksmith {
            config.router.blacksmith_offline = false;
        }
        self.validate_config(config)
    }
    pub fn validate_config(&self, c: &crate::Config) -> Result<(), String> {
        let g = &c.github;
        if !self.current(&self.plan)
            || g.auth_mode != AuthMode::GithubApp
            || g.scope != Scope::Repo
            || g.app_id != self.candidate.app_id
            || g.device_app.as_deref() != self.device_app()
            || g.device_public != self.public_app()
            || g.target != self.plan.repositories[0]
            || g.installation_id != self.installation.to_string()
            || g.repositories != self.plan.repositories
            || g.app_organization != Some(self.plan.organization)
            || g.app_billing != self.plan.needs_billing_access()
            || !g.private_repos_only
            || c.router.free_pool != self.plan.free_pool
            || c.router.github_auto != self.plan.github_auto
            || c.router.enabled != self.plan.hybrid
            || c.router.publish_state != self.plan.publish
            || c.router.blacksmith_enabled != self.plan.blacksmith
        {
            return Err("Setup changed or verification expired. Verify again.".into());
        }
        Ok(())
    }
    /// Use a fresh slot so the supervisor can keep using the old config until atomic rename.
    pub fn persist(
        &self,
        store: &dyn SecretStore,
        c: &mut crate::Config,
        save: impl FnOnce(&crate::Config) -> Result<(), String>,
    ) -> Result<(), String> {
        self.validate_config(c)?;
        // Refreshing repository access for an unchanged saved App needs no
        // additional Keychain item. New keys still use an atomic rotation.
        let key = &self.candidate.key;
        let unchanged = !c.github.key_slot.is_empty()
            && Key::saved(store, &c.github).is_ok_and(|k| k.secret == key.secret);
        // A concurrent refresh invalidates the old refresh token. Never copy
        // an earlier snapshot back out of a review into a new slot.
        if key.device_app.is_some() && key.from_store && !unchanged {
            return Err("Saved sign-in changed. Check access again.".into());
        }
        if unchanged {
            c.validate().map_err(|e| e.to_string())?;
            return save(c);
        }
        c.github.key_slot =
            crate::manifest::generate_state().map_err(|_| "Cannot allocate key reference.")?;
        c.validate().map_err(|e| e.to_string())?;
        let slot = account(&c.github);
        let failed = "Keychain write failed. Settings unchanged.";
        if store.get(&slot).map_err(|_| failed)?.is_some() {
            return Err(failed.into());
        }
        store
            .set(&slot, &self.candidate.key.secret)
            .map_err(|_| failed)?;
        let result = match store.get(&slot).ok().flatten().map(Zeroizing::new) {
            Some(v) if v == self.candidate.key.secret => save(c),
            _ => Err(failed.into()),
        };
        if result.is_err() && store.delete(&slot).is_err() {
            return Err("Save failed. An unused App key remains in Keychain.".into());
        }
        result
    }
}

#[async_trait::async_trait]
trait Api: Sync {
    async fn request(&self, path: &str, auth: &str, post: bool) -> Result<Value, String>;
}
#[async_trait::async_trait]
impl Api for reqwest::Client {
    async fn request(&self, path: &str, auth: &str, post: bool) -> Result<Value, String> {
        let url = format!("https://api.github.com{path}");
        let req = if post { self.post(url) } else { self.get(url) };
        let res = req
            .bearer_auth(auth)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .map_err(|_| "Could not reach GitHub.")?;
        if !res.status().is_success() {
            return Err(format!(
                "GitHub HTTP {}. Check the key, IDs and access.",
                res.status().as_u16()
            ));
        }
        res.json()
            .await
            .map_err(|_| "Invalid GitHub response.".into())
    }
}

enum Selection<'a> {
    Exact(&'a Plan),
    GitHub(&'a Registration),
}

impl Candidate {
    pub fn verify(self, plan: Plan) -> Result<Verified, (Self, String)> {
        self.check(Selection::Exact(&plan))
    }

    pub fn discover(self, registration: &Registration) -> Result<Verified, (Self, String)> {
        self.check(Selection::GitHub(registration))
    }

    fn check(self, selection: Selection<'_>) -> Result<Verified, (Self, String)> {
        let check = || -> Result<(u64, Plan), String> {
            if let Selection::Exact(p) = selection {
                p.validate()?;
            }
            numeric(&self.app_id)?;
            if let Some(id) = &self.installation_id {
                numeric(id)?;
            }
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Cannot start verification.")?;
            let api = reqwest::Client::builder()
                .user_agent("MiniRunner")
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|_| "Cannot initialize GitHub client.")?;
            if self.key.device_app.is_some() {
                return rt.block_on(device::inspect(&api, selection, &self));
            }
            let jwt = Zeroizing::new(
                crate::github::mint_app_jwt(
                    &self.app_id,
                    &self.key.secret,
                    crate::timeutil::now_unix(),
                )
                .map_err(|_| "Invalid RSA key.")?,
            );
            rt.block_on(inspect_installation(&api, &jwt, selection, &self))
        };
        match check() {
            Ok((installation, plan)) => Ok(Verified {
                plan,
                candidate: self,
                installation,
                checked: Instant::now(),
            }),
            Err(e) => Err((self, e)),
        }
    }
}

async fn inspect_installation(
    api: &dyn Api,
    jwt: &str,
    selection: Selection<'_>,
    c: &Candidate,
) -> Result<(u64, Plan), String> {
    let id = numeric(&c.app_id)?;
    let app = api.request("/app", jwt, false).await?;
    let owner = app["owner"]["login"]
        .as_str()
        .filter(|v| crate::config::is_github_login(v))
        .ok_or("Invalid App owner.")?;
    let (matches, permissions) = match selection {
        Selection::Exact(p) => (p.matches_owner(&app["owner"]), p.permissions()),
        Selection::GitHub(reg) => (
            match &reg.owner {
                Owner::Personal => app["owner"]["type"] == "User",
                Owner::Organization(login) => {
                    app["owner"]["type"] == "Organization" && login.eq_ignore_ascii_case(owner)
                }
            },
            reg.permissions(),
        ),
    };
    let owner_id = app["owner"]["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or("App ID or owner mismatch.")?;
    if app["id"] != id || !matches {
        return Err("App ID or owner mismatch.".into());
    }
    let organization = app["owner"]["type"] == "Organization";
    let kind = if organization { "orgs" } else { "users" };
    let inst = api
        .request(
            &format!("/{kind}/{}/installation", owner.to_ascii_lowercase()),
            jwt,
            false,
        )
        .await?;
    let installation = inst["id"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Missing installation ID.")?;
    if c.installation_id
        .as_ref()
        .is_some_and(|v| v != &installation.to_string())
        || inst["app_id"] != id
        || inst["account"]["id"] != owner_id
        || inst["account"]["type"] != app["owner"]["type"]
        || !inst["account"]["login"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case(owner))
        || inst.get("suspended_at") != Some(&Value::Null)
        || inst["repository_selection"] != "selected"
    {
        return Err(
            "Check installation ID, account, suspension and Only select repositories.".into(),
        );
    }
    let mismatch = "App, installation and token must match the reviewed permissions exactly.";
    if app["permissions"] != permissions || inst["permissions"] != permissions {
        return Err(mismatch.into());
    }
    let mut grant = api
        .request(
            &format!("/app/installations/{installation}/access_tokens"),
            jwt,
            true,
        )
        .await?;
    if grant["permissions"] != permissions {
        return Err(mismatch.into());
    }
    let Value::String(token) = grant["token"].take() else {
        return Err("Missing installation token.".into());
    };
    let token = Zeroizing::new(token);
    if token.is_empty() {
        return Err("Empty installation token.".into());
    }
    inspect_repositories(
        api,
        &token,
        selection,
        installation,
        owner,
        organization,
        false,
    )
    .await
}

async fn inspect_repositories(
    api: &dyn Api,
    token: &str,
    selection: Selection<'_>,
    installation: u64,
    owner: &str,
    organization: bool,
    device: bool,
) -> Result<(u64, Plan), String> {
    let prefix = if device {
        format!("/user/installations/{installation}")
    } else {
        "/installation".into()
    };
    let scope_error = "On GitHub, choose Only select repositories and select active private repositories from this account.";
    let mut repositories = Vec::new();
    let mut total = None;
    for page in 1.. {
        let data = api
            .request(
                &format!("{prefix}/repositories?per_page=100&page={page}"),
                token,
                false,
            )
            .await?;
        let count = data["total_count"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or(scope_error)?;
        if !device && count > MAX_TOKEN_REPOSITORIES as u64 {
            return Err(TOO_MANY_REPOSITORIES.into());
        }
        if total.replace(count).is_some_and(|n| n != count)
            || matches!(selection, Selection::Exact(p) if count != p.repositories.len() as u64)
        {
            return Err(scope_error.into());
        }
        let batch = data["repositories"].as_array().ok_or(scope_error)?;
        if batch.len() as u64 != (count - repositories.len() as u64).min(100) {
            return Err(scope_error.into());
        }
        for repo in batch {
            let name = repo["full_name"].as_str().ok_or(scope_error)?;
            if repo["private"] != true
                || repo["visibility"] != "private"
                || repo["archived"] != false
                || repo["disabled"] == true
                || !name
                    .split_once('/')
                    .is_some_and(|(login, _)| login.eq_ignore_ascii_case(owner))
            {
                return Err(scope_error.into());
            }
            if device {
                if github_target_error(Scope::Repo, name).is_some() {
                    return Err(scope_error.into());
                }
                let admin = match repo["permissions"]["admin"].as_bool() {
                    Some(admin) => admin,
                    None => {
                        api.request(&format!("/repos/{name}"), token, false).await?["permissions"]
                            ["admin"]
                            == true
                    }
                };
                if !admin {
                    return Err(
                        "Sign in with an administrator of the selected repositories.".into(),
                    );
                }
            }
            repositories.push(name.to_owned());
        }
        if repositories.len() as u64 == count {
            break;
        }
    }
    let mut plan = Plan {
        organization,
        repositories,
        github_auto: matches!(selection,Selection::GitHub(reg) if reg.github_auto),
        free_pool: match selection {
            Selection::GitHub(reg) => reg.free_pool,
            Selection::Exact(p) => p.free_pool,
        },
        hybrid: false,
        publish: false,
        billing: false,
        blacksmith: false,
    };
    plan.validate()?;
    if let Selection::Exact(review) = selection {
        let mut names = plan
            .repositories
            .iter()
            .map(|r| r.to_ascii_lowercase())
            .collect::<std::collections::HashSet<_>>();
        if !review
            .repositories
            .iter()
            .all(|r| names.remove(&r.to_ascii_lowercase()))
            || !names.is_empty()
        {
            return Err("Select exactly the reviewed repositories on GitHub.".into());
        }
        plan = review.clone();
    }
    Ok((installation, plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemorySecretStore, ACCOUNT_PAT};
    async fn check_access(
        api: &dyn Api,
        jwt: &str,
        p: &Plan,
        c: &Candidate,
    ) -> Result<u64, String> {
        inspect_installation(api, jwt, Selection::Exact(p), c)
            .await
            .map(|(id, _)| id)
    }
    fn plan() -> Plan {
        Plan {
            organization: true,
            repositories: vec!["acme/web".into()],
            free_pool: None,
            github_auto: false,
            hybrid: false,
            publish: false,
            billing: false,
            blacksmith: false,
        }
    }
    fn candidate() -> Candidate {
        Candidate {
            app_id: "21".into(),
            installation_id: Some("31".into()),
            key: Key::new(Zeroizing::new("mock-value\nsecond-line".into())),
        }
    }
    struct Mock([Value; 4]);
    #[async_trait::async_trait]
    impl Api for Mock {
        async fn request(&self, path: &str, auth: &str, post: bool) -> Result<Value, String> {
            let i = match (path, post, auth) {
                ("/app", false, "signed") => 0,
                ("/orgs/acme/installation", false, "signed") => 1,
                ("/app/installations/31/access_tokens", true, "signed") => 2,
                ("/installation/repositories?per_page=100&page=1", false, "mock") => 3,
                _ => panic!("unexpected request"),
            };
            Ok(self.0[i].clone())
        }
    }
    fn mock() -> Mock {
        let owner = json!({"id":11,"login":"Acme","type":"Organization"});
        let permissions = plan().permissions();
        Mock([
            json!({"id":21,"owner":owner,"permissions":permissions}),
            json!({"id":31,"app_id":21,"account":owner,"suspended_at":null,"repository_selection":"selected","permissions":permissions}),
            json!({"permissions":permissions,"token":"mock"}),
            json!({"total_count":1,"repositories":[{"full_name":"Acme/web","disabled":false,"archived":false,"visibility":"private","private":true}]}),
        ])
    }
    #[test]
    fn owner_and_feature_validation() {
        for target in [
            "",
            "acme",
            "bad?x/foo",
            "acme/..",
            "org/a,Org/A",
            "org/a,user/b",
        ] {
            let mut p = plan();
            p.repositories = target.split(',').map(String::from).collect();
            assert!(p.validate().is_err());
        }
        for id in ["", "0", "01", "-1", "+2", "1/api", "x"] {
            assert!(numeric(id).is_err())
        }
        let mut p = plan();
        p.billing = true;
        assert!(p.validate().is_err());
        p.hybrid = true;
        p.publish = true;
        p.blacksmith = true;
        assert!(p.validate().is_ok());
        assert_eq!(
            p.permissions(),
            json!({"administration":"write","actions":"read","metadata":"read","variables":"write","organization_administration":"read"})
        );
        p.organization = false;
        assert!(p.validate().is_err());
        p.billing = false;
        assert!(p.validate().is_err());
        p.blacksmith = false;
        assert!(p.validate().is_ok());
    }
    #[tokio::test]
    async fn imports_and_new_apps_verify_without_runner_calls() {
        for id in [Some("31".into()), None] {
            let mut c = candidate();
            c.installation_id = id;
            assert_eq!(
                check_access(&mock(), "signed", &plan(), &c).await.unwrap(),
                31
            );
        }
    }
    #[test]
    fn quick_setup_accepts_github_organization_links_only() {
        for entry in ["acme", "  acme  ", "https://github.com/acme/"] {
            assert!(Owner::organization(entry).unwrap() == Owner::Organization("acme".into()));
        }
        for entry in [
            "",
            "acme/web",
            "https://example.com/acme",
            "https://github.com/org/repo",
            "acme?key",
        ] {
            assert!(Owner::organization(entry).is_err());
        }
    }

    #[tokio::test]
    async fn quick_setup_binds_the_exact_github_selection_before_persisting() {
        let owner = Registration {
            owner: Owner::organization("acme").unwrap(),
            free_pool: None,
            github_auto: false,
        };
        let reg = Selection::GitHub(&owner);
        let mut api = mock();
        let repo = api.0[3]["repositories"][0].clone();
        api.0[3]["total_count"] = json!(2);
        api.0[3]["repositories"].as_array_mut().unwrap().push(repo);
        api.0[3]["repositories"][1]["full_name"] = json!("acme/api");
        let (installation, plan) = inspect_installation(&api, "signed", reg, &candidate())
            .await
            .unwrap();
        assert_eq!(plan.repositories, ["Acme/web", "acme/api"]);
        let verified = Verified {
            plan,
            installation,
            candidate: candidate(),
            checked: Instant::now(),
        };
        let mut config = Config::default();
        config.router.enabled = true;
        config.router.publish_state = true;
        config.router.blacksmith_enabled = true;
        verified.apply(&mut config).unwrap();
        assert!(
            !config.router.enabled
                && !config.router.publish_state
                && !config.router.blacksmith_enabled
        );
        assert!(!config.onboarding_completed && config.github.key_slot.is_empty());
        assert_eq!(config.github.repositories, verified.plan().repositories);
        assert!(verified.validate_config(&config).is_ok());
        config.github.repositories.pop();
        assert!(verified.validate_config(&config).is_err());
        for (path, value) in [
            ("/total_count", json!(0)),
            ("/total_count", json!(3)),
            ("/repositories/1/full_name", json!("unrelated/api")),
            ("/repositories/1/full_name", json!("acme/WEB")),
            ("/repositories/1/full_name", json!("acme/..")),
            ("/repositories/0/private", json!(false)),
            ("/repositories/0/visibility", json!("internal")),
            ("/repositories/0/archived", json!(true)),
            ("/repositories/0/disabled", json!(true)),
        ] {
            let mut bad = Mock(api.0.clone());
            *bad.0[3].pointer_mut(path).unwrap() = value;
            assert!(
                inspect_installation(&bad, "signed", Selection::GitHub(&owner), &candidate())
                    .await
                    .is_err(),
                "{path}"
            );
        }
        for owner in [Owner::Personal, Owner::Organization("other".into())] {
            let owner = Registration {
                owner,
                free_pool: None,
                github_auto: false,
            };
            assert!(
                inspect_installation(&api, "signed", Selection::GitHub(&owner), &candidate())
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn discovery_stops_before_saving_an_installation_too_large_to_scope() {
        let owner = Registration {
            owner: Owner::Organization("acme".into()),
            free_pool: None,
            github_auto: false,
        };
        let mut api = mock();
        api.0[3]["total_count"] = json!(501);
        assert!(
            matches!(inspect_installation(&api, "signed", Selection::GitHub(&owner), &candidate())
            .await, Err(e) if e == TOO_MANY_REPOSITORIES)
        );
    }

    #[tokio::test]
    async fn personal_discovery_verifies_every_page() {
        struct Personal;
        #[async_trait::async_trait]
        impl Api for Personal {
            async fn request(&self, path: &str, auth: &str, post: bool) -> Result<Value, String> {
                let mut m = mock();
                m.0[0]["owner"]["type"] = json!("User");
                m.0[1]["account"]["type"] = json!("User");
                if path.starts_with("/installation/") {
                    assert_eq!(auth, "mock");
                    let pages = match path {
                        "/installation/repositories?per_page=100&page=1" => 0..100,
                        "/installation/repositories?per_page=100&page=2" => 100..101,
                        _ => panic!(),
                    };
                    let mut repos = vec![];
                    for i in pages {
                        let mut repo = m.0[3]["repositories"][0].clone();
                        repo["full_name"] = json!(format!("acme/app-{i}"));
                        repos.push(repo);
                    }
                    return Ok(json!({"total_count":101,"repositories":repos}));
                }
                m.request(&path.replace("/users/", "/orgs/"), auth, post)
                    .await
            }
        }
        let (_, found) = inspect_installation(
            &Personal,
            "signed",
            Selection::GitHub(&Registration {
                owner: Owner::Personal,
                free_pool: None,
                github_auto: false,
            }),
            &candidate(),
        )
        .await
        .unwrap();
        assert_eq!(found.repositories.len(), 101);
        assert_eq!(found.repositories[100], "acme/app-100");
        assert!(!found.organization && !found.billing);
    }
    #[tokio::test]
    async fn pool_is_owner_scoped_and_all_three_grants_must_match() {
        for org in [true, false] {
            let policy = crate::config::FreePool::for_owner(org);
            let reg = Registration {
                owner: if org {
                    Owner::organization("acme").unwrap()
                } else {
                    Owner::Personal
                },
                free_pool: Some(policy),
                github_auto: false,
            };
            let grants = reg.permissions();
            assert_eq!(grants.get("variables").is_some(), org);
            assert_eq!(grants.get("organization_administration").is_some(), org);
            assert_eq!(grants["actions"], "read");
            assert!(grants.get("secrets").is_none());
            if !org {
                continue;
            }
            let mut api = mock();
            for response in api.0.iter_mut().take(3) {
                response["permissions"] = grants.clone();
            }
            for index in 0..3 {
                let mut bad = Mock(api.0.clone());
                bad.0[index]["permissions"]["organization_administration"] = Value::Null;
                assert!(inspect_installation(
                    &bad,
                    "signed",
                    Selection::GitHub(&reg),
                    &candidate()
                )
                .await
                .is_err());
            }
            let (installation, plan) =
                inspect_installation(&api, "signed", Selection::GitHub(&reg), &candidate())
                    .await
                    .unwrap();
            let verified = Verified {
                plan,
                installation,
                checked: Instant::now(),
                candidate: candidate(),
            };
            let mut config = Config::default();
            verified.apply(&mut config).unwrap();
            assert!(config.github.app_billing);
            assert_eq!(config.router.free_pool, Some(policy));
            config.validate().unwrap();
            assert_eq!(Config::parse(&config.to_toml().unwrap()).unwrap(), config);
            config.router.github_auto = true;
            assert!(config.validate().is_err());
            config.router.github_auto = false;
            config.router.free_pool = None;
            assert!(verified.validate_config(&config).is_err());
        }
    }

    #[tokio::test]
    async fn auto_requires_variables_write_from_app_installation_and_token() {
        let reg = Registration {
            owner: Owner::organization("acme").unwrap(),
            free_pool: None,
            github_auto: true,
        };
        let mut api = mock();
        for response in api.0.iter_mut().take(3) {
            response["permissions"] = reg.permissions();
        }
        for index in 0..3 {
            for permission in [json!("read"), Value::Null] {
                let mut bad = Mock(api.0.clone());
                bad.0[index]["permissions"]["variables"] = permission;
                assert!(inspect_installation(
                    &bad,
                    "signed",
                    Selection::GitHub(&reg),
                    &candidate()
                )
                .await
                .is_err());
            }
        }
        let (installation, plan) =
            inspect_installation(&api, "signed", Selection::GitHub(&reg), &candidate())
                .await
                .unwrap();
        assert!(plan.github_auto && !plan.publish && !plan.billing);
        let verified = Verified {
            plan,
            installation,
            checked: Instant::now(),
            candidate: candidate(),
        };
        let mut config = Config::default();
        verified.apply(&mut config).unwrap();
        assert_eq!(config.github.app_organization, Some(true));
        assert!(config.router.github_auto && !config.router.enabled);
        config.router.github_auto = false;
        assert!(verified.validate_config(&config).is_err());
    }

    #[tokio::test]
    async fn reject_wrong_identity_suspension_or_all_repos() {
        for (i, path, v) in [
            (0, "/owner/id", json!(null)),
            (0, "/owner/id", json!(0)),
            (1, "/account/id", json!(12)),
            (1, "/account/id", json!(null)),
            (0, "/owner/login", json!("elsewhere")),
            (0, "/owner/type", json!("User")),
            (0, "/id", json!(22)),
            (1, "/id", json!(32)),
            (1, "/app_id", json!(22)),
            (1, "/account/login", json!("other")),
            (1, "/suspended_at", json!("date")),
            (1, "/repository_selection", json!("all")),
        ] {
            let mut m = mock();
            *m.0[i].pointer_mut(path).unwrap() = v;
            assert!(
                check_access(&m, "signed", &plan(), &candidate())
                    .await
                    .is_err(),
                "{path}"
            );
        }
    }
    #[tokio::test]
    async fn permissions_must_match_at_all_three_layers() {
        for i in 0..3 {
            for (name, level) in [
                ("actions", "write"),
                ("administration", "read"),
                ("contents", "write"),
                ("variables", "write"),
            ] {
                let mut m = mock();
                m.0[i]["permissions"][name] = json!(level);
                assert!(check_access(&m, "signed", &plan(), &candidate())
                    .await
                    .is_err());
            }
        }
        let mut p = plan();
        p.hybrid = true;
        p.publish = true;
        assert!(check_access(&mock(), "signed", &p, &candidate())
            .await
            .is_err());
        let mut m = mock();
        for response in m.0.iter_mut().take(3) {
            response["permissions"] = p.permissions()
        }
        assert!(check_access(&m, "signed", &p, &candidate()).await.is_ok());
    }
    #[tokio::test]
    async fn reject_extra_missing_public_archived_or_substituted_repos() {
        for (path, v) in [
            ("/total_count", json!(2)),
            ("/repositories", json!([])),
            ("/repositories/0/full_name", json!("acme/other")),
            ("/repositories/0/archived", json!(true)),
            ("/repositories/0/private", json!(false)),
            ("/repositories/0/visibility", json!("internal")),
        ] {
            let mut m = mock();
            *m.0[3].pointer_mut(path).unwrap() = v;
            assert!(
                check_access(&m, "signed", &plan(), &candidate())
                    .await
                    .is_err(),
                "{path}"
            );
        }
    }
    fn verified() -> (Verified, Config) {
        let mut c = Config::default();
        c.github.scope = Scope::Repo;
        c.github.target = "acme/web".into();
        c.github.repositories = plan().repositories;
        c.github.app_id = "21".into();
        c.github.installation_id = "31".into();
        c.github.app_organization = Some(true);
        c.github.app_billing = false;
        c.onboarding_completed = true;
        (
            Verified {
                plan: plan(),
                candidate: candidate(),
                installation: 31,
                checked: Instant::now(),
            },
            c,
        )
    }
    #[test]
    fn verified_app_replaces_fixed_runners_after_drain() {
        let (verified, _) = verified();
        let mut c = crate::fixed::test_config();
        assert!(c.is_fixed() && !c.router.github_enabled);
        verified.apply(&mut c).unwrap();
        assert_eq!(c.github.auth_mode, AuthMode::GithubApp);
        assert!(c.github.fixed.is_none());
        assert!(c.router.github_enabled);
        assert_eq!(c.runners.min_idle, 1);
        assert_eq!(c.local_label(), "minirunner-linux");
        c.validate().unwrap();
    }

    #[test]
    fn expired_or_changed_review_cannot_save() {
        let (mut v, mut c) = verified();
        assert!(v.validate_config(&c).is_ok());
        c.github.app_organization = None;
        assert!(v.validate_config(&c).is_err());
        c.github.app_organization = Some(true);
        c.github.app_billing = true;
        assert!(v.validate_config(&c).is_err());
        c.github.app_billing = false;
        c.router.publish_state = true;
        assert!(v.validate_config(&c).is_err());
        c.router.publish_state = false;
        c.router.enabled = true;
        assert!(v.validate_config(&c).is_err());
        c.router.enabled = false;
        c.github.repositories.push("acme/private".into());
        assert!(v.validate_config(&c).is_err());
        c.github.repositories.pop();
        v.checked -= Duration::from_secs(301);
        assert!(v
            .persist(&MemorySecretStore::new(), &mut c, |_| panic!())
            .is_err());
        assert!(c.github.key_slot.is_empty());
    }
    #[test]
    fn switching_to_a_private_app_is_atomic_and_requires_fresh_standby_consent() {
        let (mut private, mut saved) = verified();
        let store = MemorySecretStore::new();
        let pool = Some(crate::config::FreePool::for_owner(true));
        private.plan.free_pool = pool;
        saved.router.free_pool = pool;
        saved.router.pool_standby = true;
        saved.github.app_billing = true;
        saved.github.device_app = Some("old-app".into());
        saved.github.device_public = true;
        saved.github.app_id = "41".into();
        saved.github.installation_id = "51".into();
        saved.github.key_slot = "1".repeat(32);
        saved.github.repositories.push("acme/old".into());
        saved.github.weights.insert("acme/old".into(), 2);
        let old_slot = account(&saved.github);
        store.set(&old_slot, "old-device-credential").unwrap();
        let mut draft = saved.clone();
        private.apply(&mut draft).unwrap();
        assert!(draft.github.device_app.is_none() && !draft.github.device_public);
        assert_eq!(draft.github.repositories, ["acme/web"]);
        assert!(draft.github.weights.is_empty());
        assert!(!draft.router.pool_standby);
        assert_eq!(draft.router.free_pool, pool);
        assert!(private
            .persist(&store, &mut draft, |_| Err("disk".into()))
            .is_err());
        assert!(store.get(&account(&draft.github)).unwrap().is_none());
        assert_eq!(
            store.get(&old_slot).unwrap().as_deref(),
            Some("old-device-credential")
        );

        private
            .persist(&store, &mut draft, |cfg| {
                let serialized = cfg.to_toml().unwrap();
                assert!(!serialized.contains("old-device-credential"));
                assert!(!serialized.contains("mock-value"));
                assert_eq!(cfg.github.app_id, "21");
                assert_eq!(cfg.github.installation_id, "31");
                Ok(())
            })
            .unwrap();
        assert_ne!(account(&draft.github), old_slot);
        assert!(Key::saved(&store, &draft.github)
            .unwrap()
            .device_app
            .is_none());
        assert_eq!(
            store.get(&old_slot).unwrap().as_deref(),
            Some("old-device-credential")
        );
        assert!(saved.router.pool_standby && saved.github.device_public);
    }

    #[test]
    fn rollback_and_rotation_keep_legacy_credentials_and_never_serialize_pem() {
        let (v, mut c) = verified();
        let store = MemorySecretStore::new();
        store.set(ACCOUNT_APP_KEY, "old").unwrap();
        store.set(ACCOUNT_PAT, "old-pat").unwrap();
        assert_eq!(account(&c.github), ACCOUNT_APP_KEY);
        assert!(v.persist(&store, &mut c, |_| Err("disk".into())).is_err());
        assert!(store.get(&account(&c.github)).unwrap().is_none());
        v.persist(&store, &mut c, |cfg| {
            let raw = cfg.to_toml().unwrap();
            assert!(!raw.contains("mock-value"));
            assert_eq!(Config::parse(&raw).unwrap(), *cfg);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            &**Key::saved(&store, &c.github).unwrap().secret,
            "mock-value\nsecond-line"
        );
        let slot = c.github.key_slot.clone();
        v.persist(&store, &mut c, |_| Ok(())).unwrap();
        assert_eq!(slot, c.github.key_slot);
        assert_eq!(store.get(ACCOUNT_APP_KEY).unwrap().unwrap(), "old");
        assert_eq!(store.get(ACCOUNT_PAT).unwrap().unwrap(), "old-pat");
    }
    #[test]
    fn local_pem_refuses_invalid_oversized_or_linked_files_without_echoing() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("private-name.pem");
        for data in [
            "-----BEGIN RSA PRIVATE KEY-----\nfixture-only\n-----END RSA PRIVATE KEY-----"
                .to_string(),
            "x".repeat(65537),
        ] {
            std::fs::write(&path, data).unwrap();
            let e = Key::read(&path).err().unwrap();
            assert!(!e.contains("fixture-only") && !e.contains("private-name"));
        }
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(Key::read(&link).is_err());
        assert!(Key::read(root.path()).is_err());
        let (_, error) = candidate().verify(plan()).err().unwrap();
        assert_eq!(error, "Invalid RSA key.");
    }
}
