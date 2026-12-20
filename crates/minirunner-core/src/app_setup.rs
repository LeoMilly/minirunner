//! Reviewed, repository-scoped GitHub App onboarding. No runner APIs or secret writes during verification.
use crate::config::{github_target_error, AuthMode, GithubConfig, Scope};
use crate::secrets::{SecretStore, ACCOUNT_APP_KEY};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[derive(Clone, PartialEq, Eq)]
pub struct Plan {
    pub organization: bool,
    pub repositories: Vec<String>,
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
        if github_target_error(Scope::Org, self.owner()).is_some()
            || self.repositories.iter().enumerate().any(|(i, r)| {
                r.trim() != r
                    || github_target_error(Scope::Repo, r).is_some()
                    || !r
                        .split('/')
                        .next()
                        .unwrap()
                        .eq_ignore_ascii_case(self.owner())
                    || self.repositories[..i]
                        .iter()
                        .any(|v| v.eq_ignore_ascii_case(r))
            })
        {
            return Err("Enter distinct owner/repo names for one owner.".into());
        }
        if (!self.hybrid && (self.billing || self.publish || self.blacksmith))
            || ((self.billing || self.blacksmith) && !self.organization)
        {
            return Err("Check Hybrid and organization settings.".into());
        }
        Ok(())
    }
    pub fn permissions(&self) -> Value {
        let mut p = json!({"administration":"write","actions":"read","metadata":"read"});
        if self.publish {
            p["variables"] = json!("write")
        }
        if self.billing {
            p["organization_administration"] = json!("read")
        }
        p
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
pub struct Key(Zeroizing<String>);
impl Key {
    pub(crate) fn new(pem: String) -> Self {
        Self(Zeroizing::new(pem))
    }
    pub fn saved(store: &dyn SecretStore, g: &GithubConfig) -> Result<Self, String> {
        store
            .get(&account(g))
            .ok()
            .flatten()
            .map(Self::new)
            .ok_or_else(|| "Saved App key unavailable.".into())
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
        Ok(Self(pem))
    }
}

pub fn account(g: &GithubConfig) -> String {
    if g.key_slot.is_empty() {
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
    pub fn ids(&self) -> (&str, String) {
        (&self.candidate.app_id, self.installation.to_string())
    }
    pub fn current(&self, plan: &Plan) -> bool {
        &self.plan == plan && self.checked.elapsed() < Duration::from_secs(300)
    }
    pub fn into_candidate(self) -> Candidate {
        self.candidate
    }
    pub fn validate_config(&self, c: &crate::Config) -> Result<(), String> {
        let g = &c.github;
        if !self.current(&self.plan)
            || g.auth_mode != AuthMode::GithubApp
            || g.scope != Scope::Repo
            || g.app_id != self.candidate.app_id
            || g.installation_id != self.installation.to_string()
            || g.repositories != self.plan.repositories
            || !g.private_repos_only
            || c.router.enabled != self.plan.hybrid
            || (c.router.enabled
                && (c.router.publish_state != self.plan.publish
                    || c.router.blacksmith_enabled != self.plan.blacksmith
                    || g.app_billing != self.plan.billing))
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
        c.github.key_slot =
            crate::manifest::generate_state().map_err(|_| "Cannot allocate key reference.")?;
        c.validate().map_err(|e| e.to_string())?;
        let slot = account(&c.github);
        let failed = "Keychain write failed. Settings unchanged.";
        if store.get(&slot).map_err(|_| failed)?.is_some() {
            return Err(failed.into());
        }
        store
            .set(&slot, &self.candidate.key.0)
            .map_err(|_| failed)?;
        let result = match store.get(&slot).ok().flatten().map(Zeroizing::new) {
            Some(v) if v == self.candidate.key.0 => save(c),
            _ => Err(failed.into()),
        };
        if result.is_err() && store.delete(&slot).is_err() {
            return Err("Save failed. An unused App key remains in Keychain.".into());
        }
        result
    }
}

#[async_trait::async_trait]
trait Api {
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

impl Candidate {
    pub fn verify(self, plan: Plan) -> Result<Verified, (Self, String)> {
        let check = || -> Result<u64, String> {
            plan.validate()?;
            numeric(&self.app_id)?;
            if let Some(id) = &self.installation_id {
                numeric(id)?;
            }
            let jwt = Zeroizing::new(
                crate::github::mint_app_jwt(&self.app_id, &self.key.0, crate::timeutil::now_unix())
                    .map_err(|_| "Invalid RSA key.")?,
            );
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
            rt.block_on(check_access(&api, &jwt, &plan, &self))
        };
        match check() {
            Ok(installation) => Ok(Verified {
                plan,
                candidate: self,
                installation,
                checked: Instant::now(),
            }),
            Err(e) => Err((self, e)),
        }
    }
}

async fn check_access(api: &dyn Api, jwt: &str, plan: &Plan, c: &Candidate) -> Result<u64, String> {
    let id = numeric(&c.app_id)?;
    let app = api.request("/app", jwt, false).await?;
    if app["id"] != id || !plan.matches_owner(&app["owner"]) {
        return Err("App ID or owner mismatch.".into());
    }
    let kind = if plan.organization { "orgs" } else { "users" };
    let inst = api
        .request(
            &format!("/{kind}/{}/installation", plan.owner()),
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
        || !plan.matches_owner(&inst["account"])
        || inst.get("suspended_at") != Some(&Value::Null)
        || inst["repository_selection"] != "selected"
    {
        return Err(
            "Check installation ID, account, suspension and Only select repositories.".into(),
        );
    }
    let permissions = plan.permissions();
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
    let mut pending = plan.repositories.clone();
    let scope_error = "Select exactly the reviewed private, active repositories on GitHub.";
    for page in 1..=plan.repositories.len().div_ceil(100) {
        let data = api
            .request(
                &format!("/installation/repositories?per_page=100&page={page}"),
                &token,
                false,
            )
            .await?;
        if data["total_count"] != plan.repositories.len() {
            return Err(scope_error.into());
        }
        for repo in data["repositories"].as_array().ok_or(scope_error)? {
            let name = repo["full_name"].as_str().ok_or(scope_error)?;
            if repo["private"] != true
                || repo["visibility"] != "private"
                || repo["archived"] != false
                || repo["disabled"] == true
            {
                return Err(scope_error.into());
            }
            let pos = pending
                .iter()
                .position(|v| v.eq_ignore_ascii_case(name))
                .ok_or(scope_error)?;
            pending.swap_remove(pos);
        }
    }
    if !pending.is_empty() {
        return Err(scope_error.into());
    }
    Ok(installation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, MemorySecretStore, ACCOUNT_PAT};
    fn plan() -> Plan {
        Plan {
            organization: true,
            repositories: vec!["acme/web".into()],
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
            key: Key::new("mock-value\nsecond-line".into()),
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
        let owner = json!({"login":"Acme","type":"Organization"});
        let permissions = plan().permissions();
        Mock([
            json!({"id":21,"owner":owner,"permissions":permissions}),
            json!({"id":31,"app_id":21,"account":owner,"suspended_at":null,"repository_selection":"selected","permissions":permissions}),
            json!({"permissions":permissions,"token":"mock"}),
            json!({"total_count":1,"repositories":[{"full_name":"Acme/web","archived":false,"visibility":"private","private":true}]}),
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
    #[tokio::test]
    async fn reject_wrong_identity_suspension_or_all_repos() {
        for (i, path, v) in [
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
    fn expired_or_changed_review_cannot_save() {
        let (mut v, mut c) = verified();
        assert!(v.validate_config(&c).is_ok());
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
            &**Key::saved(&store, &c.github).unwrap().0,
            "mock-value\nsecond-line"
        );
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
