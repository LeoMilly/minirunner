//! Sign in to an already registered GitHub App. The native client knows
//! only public App identifiers. No App private key or client secret is needed.
pub mod public;

use super::{
    inspect_repositories, numeric, Api, Candidate, Key, Owner, Plan, Registration, Selection,
};
use crate::config::GithubConfig;
use crate::timeutil::now_unix;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

pub const VERIFY_URL: &str = "https://github.com/login/device";
const EXPIRED: &str = "GitHub sign-in expired. Sign in to the installed App again.";
const DENIED: &str = "GitHub sign-in canceled.";
const INVALID: &str = "GitHub returned an invalid device authorization response.";
const APP_ERROR: &str = "Check the GitHub App link and enable Device flow in its settings.";
const WRONG_APP: &str = "The GitHub App, owner or permissions do not match this connection.";
const PRIVATE_APP: &str = "Cannot look up this App. For a private App, use its name followed by @ and the public client ID.";
const SCOPE_ERROR: &str =
    "Install the App for this account with Only select repositories, then check access again.";

/// Short guidance for device-specific errors in the Korean setup wizard.
pub fn korean_help(error: &str) -> &str {
    match error {
        public::NOT_PUBLIC => "사용할 수 있는 공개 GitHub 앱인지 배포자에게 확인하세요.",
        public::STALE => {
            "설치 또는 저장소 권한이 바뀌었습니다. 목록을 새로고침하고 다시 선택하세요."
        }
        public::EMPTY => "이 Mac에서 실행할 비공개 저장소를 선택하세요.",
        PRIVATE_APP => {
            "앱을 찾지 못했습니다. 비공개 앱은 앱 이름 뒤에 @와 공개 Client ID를 붙여 입력하세요."
        }
        APP_ERROR => "앱 주소를 확인하고 GitHub 앱 설정에서 Enable Device Flow를 켜세요.",
        WRONG_APP => "GitHub 앱과 소유자, 선택한 배정 방식에 필요한 권한을 확인하세요.",
        SCOPE_ERROR => {
            "해당 계정에 앱을 설치하고 Only select repositories에서 비공개 저장소를 고르세요."
        }
        DENIED => "GitHub 로그인을 취소했습니다.",
        EXPIRED => "인증이 만료됐습니다. 설치한 앱에 다시 로그인하세요.",
        INVALID => "기기 인증 응답을 확인하지 못했습니다. 앱의 사용자 토큰 만료 설정을 확인하세요.",
        "Sign in with an administrator of the selected repositories." => {
            "선택한 모든 저장소에 관리 권한이 있는 GitHub 계정으로 로그인하세요."
        }
        super::TOO_MANY_REPOSITORIES => "실행 토큰을 선택한 저장소로 제한하려면 GitHub에서 저장소를 500개 이하로 선택하세요.",
        "App ID or owner mismatch." => "앱과 저장소 소유자가 일치하는지 확인하세요.",
        "Check installation ID, account, suspension and Only select repositories." => "앱 설치 계정과 중지 여부를 확인하고 Only select repositories를 선택하세요.",
        "App, installation and token must match the reviewed permissions exactly." => "선택한 러너에 필요한 권한과 GitHub 앱의 승인 권한이 일치해야 합니다.",
        "On GitHub, choose Only select repositories and select active private repositories from this account." => "GitHub에서 Only select repositories를 고르고 이 계정의 활성 비공개 저장소만 선택하세요.",
        "GitHub setup timed out. Retry in MiniRunner." => "연결 시간이 지났습니다. MiniRunner에서 다시 시작하세요.",
        _ => error,
    }
}

#[derive(Clone)]
pub struct App {
    pub slug: String,
    client: Option<String>,
    expected_id: Option<u64>,
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 100
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn client_id(value: &str) -> bool {
    value.starts_with("Iv")
        && (10..=64).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.')
}

impl App {
    /// Private Apps can supply their public client ID after the slug. Never
    /// take a hostname, OAuth endpoint or redirect URL from configuration.
    pub fn parse(input: &str) -> Result<Self, String> {
        let raw = input.trim().trim_end_matches('/');
        let name = raw
            .strip_prefix("https://github.com/apps/")
            .or_else(|| raw.strip_prefix("github.com/apps/"))
            .unwrap_or(raw);
        let name = name.strip_suffix("/installations/new").unwrap_or(name);
        let (slug, client) = match name.split_once('@') {
            Some((slug, id)) if client_id(id) => (slug, Some(id.to_owned())),
            Some(_) => return Err(APP_ERROR.into()),
            None => (name, None),
        };
        if !valid_slug(slug) {
            return Err("Enter the GitHub App name or its github.com/apps/ link.".into());
        }
        Ok(Self {
            slug: slug.to_ascii_lowercase(),
            client,
            expected_id: None,
        })
    }

    /// Recover a lost Keychain item only for the original public registration.
    pub fn pin_saved_app(&mut self, g: &GithubConfig) -> Result<(), String> {
        if !g.device_public || g.device_app.as_deref() != Some(&self.slug) {
            return Err(WRONG_APP.into());
        }
        self.expected_id = Some(numeric(&g.app_id)?);
        Ok(())
    }

    /// Reuse the public ID for a private App even after its OAuth grant
    /// expires. A link explicitly entered by the user takes precedence.
    pub fn reuse_public_id(&mut self, key: &Key, g: &GithubConfig) {
        if self.client.is_none() && g.device_app.as_deref() == Some(self.slug.as_str()) {
            if let Some(s) = numeric(&g.app_id)
                .ok()
                .and_then(|id| Session::read(&key.secret, &self.slug, id).ok())
            {
                self.client = Some(s.client.clone());
            }
        }
    }

    pub fn install_url(&self) -> String {
        crate::manifest::install_url(&self.slug)
    }
}

/// Preselect the same permissions verified on the Mac. GitHub still asks
/// the administrator to enable Device Flow and review the registration.
pub fn team_url(input: &str) -> Result<String, String> {
    let Owner::Organization(owner) = Owner::organization(input)? else {
        unreachable!()
    };
    registration_url(Some(&owner), false)
}

fn registration_url(owner: Option<&str>, public: bool) -> Result<String, String> {
    let url = match owner {
        Some(owner) => format!("https://github.com/organizations/{owner}/settings/apps/new"),
        None => "https://github.com/settings/apps/new".into(),
    };
    let mut url = reqwest::Url::parse(&url).map_err(|_| APP_ERROR)?;
    let name = owner.map_or_else(
        || "MiniRunner".to_owned(),
        |owner| format!("MiniRunner-{}", owner.chars().take(20).collect::<String>()),
    );
    let homepage = owner.map_or_else(
        || "https://github.com/".to_owned(),
        |owner| format!("https://github.com/{owner}"),
    );
    let permissions =
        super::pool_permissions(false, Some(crate::config::FreePool::for_owner(true)));
    let mut query = url.query_pairs_mut();
    query
        .append_pair("name", &name)
        .append_pair("url", &homepage)
        .append_pair("webhook_active", "false")
        .append_pair("public", if public { "true" } else { "false" })
        .append_pair("request_oauth_on_install", "false");
    for (key, value) in permissions.as_object().ok_or(APP_ERROR)? {
        query.append_pair(key, value.as_str().ok_or(APP_ERROR)?);
    }
    drop(query);
    Ok(url.into())
}

/// Distributors can build an organization edition. This is public metadata,
/// never a token. A normal build still supports pasting an App link.
pub fn preset() -> Option<(&'static str, &'static str)> {
    let (owner, link) = option_env!("MINIRUNNER_POOL_APP")?.split_once('/')?;
    if crate::config::is_github_login(owner) && App::parse(link).is_ok() {
        Some((owner, link))
    } else {
        None
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("MiniRunner")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "Cannot initialize GitHub client.".into())
}

#[async_trait::async_trait]
trait DeviceApi: Api {
    async fn public_app(&self, slug: &str) -> Result<Value, String>;
    async fn post(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, String>;
}

#[async_trait::async_trait]
impl DeviceApi for reqwest::Client {
    async fn public_app(&self, slug: &str) -> Result<Value, String> {
        let metadata = self
            .get(format!("https://api.github.com/apps/{slug}"))
            .send()
            .await
            .map_err(|_| APP_ERROR)?;
        if !metadata.status().is_success() {
            return Err(PRIVATE_APP.into());
        }
        metadata.json().await.map_err(|_| APP_ERROR.into())
    }
    async fn post(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        let response = self
            .post(format!("https://github.com/login/{path}"))
            .header("Accept", "application/json")
            .form(fields)
            .send()
            .await
            .map_err(|_| "Cannot reach GitHub sign-in.")?;
        if !response.status().is_success() {
            return Err(format!(
                "GitHub sign-in HTTP {}. {APP_ERROR}",
                response.status().as_u16()
            ));
        }
        response.json().await.map_err(|_| INVALID.into())
    }
}

fn take(value: &mut Value, name: &str) -> Result<String, String> {
    match value.get_mut(name).map(Value::take) {
        Some(Value::String(s))
            if (1..=4096).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_graphic()) =>
        {
            Ok(s)
        }
        _ => Err(INVALID.into()),
    }
}

struct Challenge {
    secret: Zeroizing<String>,
    code: String,
    interval: Duration,
    expires: Instant,
}
impl Challenge {
    fn parse(mut raw: Value) -> Result<Self, String> {
        if raw["verification_uri"] != VERIFY_URL {
            return Err(APP_ERROR.into());
        }
        let code = take(&mut raw, "user_code")?;
        if !(6..=20).contains(&code.len())
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(INVALID.into());
        }
        let secs = raw["expires_in"]
            .as_u64()
            .filter(|s| (1..=3600).contains(s))
            .ok_or(INVALID)?;
        let interval = raw["interval"].as_u64().unwrap_or(5).max(1);
        if interval >= secs {
            return Err(INVALID.into());
        }
        Ok(Self {
            code,
            secret: Zeroizing::new(take(&mut raw, "device_code")?),
            interval: Duration::from_secs(interval),
            expires: Instant::now() + Duration::from_secs(secs),
        })
    }

    fn pending(&mut self, result: &Value) -> Result<bool, String> {
        match result.get("error").and_then(Value::as_str) {
            None => Ok(false),
            Some("authorization_pending") => Ok(true),
            Some("slow_down") => {
                self.interval = (self.interval + Duration::from_secs(5)).max(Duration::from_secs(
                    result["interval"].as_u64().unwrap_or(0).min(3600),
                ));
                Ok(true)
            }
            Some("access_denied") => Err(DENIED.into()),
            Some("expired_token" | "incorrect_device_code") => Err(EXPIRED.into()),
            Some(_) => Err(APP_ERROR.into()),
        }
    }

    async fn wait(&self, cancel: &AtomicBool) -> Result<(), String> {
        let next = Instant::now() + self.interval;
        while Instant::now() < next {
            if cancel.load(Ordering::Relaxed) {
                return Err(DENIED.into());
            }
            if Instant::now() >= self.expires {
                return Err(EXPIRED.into());
            }
            tokio::time::sleep(
                next.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(150)),
            )
            .await;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(DENIED.into());
        }
        if Instant::now() >= self.expires {
            return Err(EXPIRED.into());
        }
        Ok(())
    }
}

/// The serialized form is only used in the current user's Keychain.
#[derive(Serialize, Deserialize)]
struct Session {
    slug: String,
    client: String,
    app: u64,
    user: u64,
    token: String,
    expires: u64,
    refresh: String,
    refresh_until: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<public::Grant>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.token.zeroize();
        self.refresh.zeroize();
    }
}
impl Session {
    fn ingest(&mut self, mut reply: Value, now: u64) -> Result<(), String> {
        if !reply["token_type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("bearer"))
        {
            return Err(EXPIRED.into());
        }
        let expiry = |field: &str| {
            reply[field]
                .as_u64()
                .filter(|v| *v > 60)
                .and_then(|v| now.checked_add(v))
                .ok_or(INVALID)
        };
        self.expires = expiry("expires_in")?;
        self.refresh_until = expiry("refresh_token_expires_in")?;
        self.token.zeroize();
        self.refresh.zeroize();
        self.token = take(&mut reply, "access_token")?;
        self.refresh = take(&mut reply, "refresh_token")?;
        Ok(())
    }
    fn read(raw: &str, slug: &str, app: u64) -> Result<Self, String> {
        let s: Self = serde_json::from_str(raw).map_err(|_| EXPIRED)?;
        if s.slug != slug
            || s.app != app
            || s.user == 0
            || s.token.is_empty()
            || s.refresh.is_empty()
            || !client_id(&s.client)
        {
            return Err(WRONG_APP.into());
        }
        Ok(s)
    }
    fn encoded(&self) -> Result<Zeroizing<String>, String> {
        serde_json::to_string(self)
            .map(Zeroizing::new)
            .map_err(|_| INVALID.into())
    }
}

/// Call on the setup thread. The callback gets only the short, human-readable
/// code. OAuth codes and tokens are never passed to the browser or logs.
pub fn login(
    app: &App,
    reg: &Registration,
    cancel: &AtomicBool,
    show: impl FnOnce(String),
) -> Result<Candidate, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start GitHub sign-in.")?;
    rt.block_on(authorize(&client()?, app, reg, cancel, show))
}

async fn authorize(
    api: &dyn DeviceApi,
    app: &App,
    reg: &Registration,
    cancel: &AtomicBool,
    show: impl FnOnce(String),
) -> Result<Candidate, String> {
    let session = start_session(api, app, &reg.permissions(), cancel, show).await?;
    session.candidate(None)
}

impl Session {
    fn candidate(&self, installation_id: Option<String>) -> Result<Candidate, String> {
        Ok(Candidate {
            app_id: self.app.to_string(),
            installation_id,
            key: Key {
                secret: self.encoded()?,
                device_app: Some(self.slug.as_str().into()),
                from_store: false,
                device_public: self.grant.is_some(),
            },
        })
    }
}

async fn start_session(
    api: &dyn DeviceApi,
    app: &App,
    permissions: &Value,
    cancel: &AtomicBool,
    show: impl FnOnce(String),
) -> Result<Session, String> {
    let id = match &app.client {
        Some(id) => id.clone(),
        None => {
            let data = api.public_app(&app.slug).await?;
            if data["slug"] != app.slug || &data["permissions"] != permissions {
                return Err(WRONG_APP.into());
            }
            data["client_id"]
                .as_str()
                .filter(|s| client_id(s))
                .ok_or(APP_ERROR)?
                .to_owned()
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(DENIED.into());
    }
    let mut challenge = Challenge::parse(api.post("device/code", &[("client_id", &id)]).await?)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(DENIED.into());
    }
    show(challenge.code.clone());
    let mut session = Session {
        slug: app.slug.clone(),
        client: id,
        app: 0,
        user: 0,
        token: String::new(),
        expires: 0,
        refresh: String::new(),
        refresh_until: 0,
        grant: None,
    };
    loop {
        challenge.wait(cancel).await?;
        let response = api
            .post(
                "oauth/access_token",
                &[
                    ("client_id", &session.client),
                    ("device_code", &challenge.secret),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ],
            )
            .await?;
        if challenge.pending(&response)? {
            continue;
        }
        session.ingest(response, now_unix())?;
        break;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(DENIED.into());
    }
    let meta = api
        .request(&format!("/apps/{}", app.slug), &session.token, false)
        .await?;
    if meta["slug"] != app.slug
        || meta["client_id"] != session.client
        || &meta["permissions"] != permissions
    {
        return Err(WRONG_APP.into());
    }
    session.app = meta["id"].as_u64().filter(|i| *i > 0).ok_or(WRONG_APP)?;
    let user = api.request("/user", &session.token, false).await?;
    session.user = user["id"].as_u64().filter(|i| *i > 0).ok_or(WRONG_APP)?;
    Ok(session)
}

/// A changed or incomplete page must never be interpreted as the whole grant.
async fn collection(
    api: &dyn Api,
    auth: &str,
    path: &str,
    key: &str,
) -> Result<Vec<Value>, String> {
    let mut values = Vec::new();
    let mut total = None;
    for page in 1.. {
        let mut data = api
            .request(&format!("{path}?per_page=100&page={page}"), auth, false)
            .await?;
        let count = data["total_count"].as_u64().ok_or(SCOPE_ERROR)?;
        let batch = data
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .ok_or(SCOPE_ERROR)?;
        if total.replace(count).is_some_and(|n| n != count)
            || batch.len() as u64 != (count - values.len() as u64).min(100)
        {
            return Err(SCOPE_ERROR.into());
        }
        values.append(batch);
        if values.len() as u64 == count {
            break;
        }
    }
    Ok(values)
}

pub(super) async fn inspect(
    api: &dyn Api,
    selection: Selection<'_>,
    candidate: &Candidate,
) -> Result<(u64, Plan), String> {
    let slug = candidate
        .key
        .device_app
        .as_deref()
        .filter(|s| valid_slug(s))
        .ok_or(WRONG_APP)?;
    let s = Session::read(&candidate.key.secret, slug, numeric(&candidate.app_id)?)?;
    if s.expires <= now_unix() + 60 {
        return Err(EXPIRED.into());
    }
    if candidate.key.device_public != s.grant.is_some() {
        return Err(WRONG_APP.into());
    }
    if let Some(grant) = &s.grant {
        return public::recheck(api, &s, grant, selection, candidate).await;
    }
    let auth = &s.token;
    let user = api.request("/user", auth, false).await?;
    if user["id"] != s.user {
        return Err(WRONG_APP.into());
    }
    let personal = user["login"]
        .as_str()
        .filter(|v| crate::config::is_github_login(v))
        .ok_or(WRONG_APP)?;
    let (organization, owner, permissions) = match &selection {
        Selection::GitHub(r) => match &r.owner {
            Owner::Personal => (false, personal, r.permissions()),
            Owner::Organization(o) => (true, o.as_str(), r.permissions()),
        },
        Selection::Exact(p)
            if !p.hybrid && (p.organization || p.owner().eq_ignore_ascii_case(personal)) =>
        {
            (p.organization, p.owner(), p.permissions())
        }
        _ => return Err(WRONG_APP.into()),
    };
    let meta = api.request(&format!("/apps/{slug}"), auth, false).await?;
    if meta["id"] != s.app
        || meta["slug"] != slug
        || meta["client_id"] != s.client
        || meta["permissions"] != permissions
    {
        return Err(WRONG_APP.into());
    }
    let mut found = None;
    for inst in collection(api, auth, "/user/installations", "installations").await? {
        if inst["app_id"] != s.app
            || !inst["account"]["login"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case(owner))
        {
            continue;
        }
        if found.is_some()
            || inst["app_slug"] != slug
            || inst["account"]["type"] != if organization { "Organization" } else { "User" }
            || !organization && inst["account"]["id"] != s.user
            || inst.get("suspended_at") != Some(&Value::Null)
            || inst["repository_selection"] != "selected"
            || inst["permissions"] != permissions
        {
            return Err(SCOPE_ERROR.into());
        }
        found = Some(inst["id"].as_u64().filter(|i| *i > 0).ok_or(SCOPE_ERROR)?);
    }
    let installation = found.ok_or(SCOPE_ERROR)?;
    if candidate
        .installation_id
        .as_deref()
        .is_some_and(|v| v != installation.to_string())
    {
        return Err(WRONG_APP.into());
    }
    inspect_repositories(
        api,
        auth,
        selection,
        installation,
        owner,
        organization,
        true,
    )
    .await
}

/// The caller serializes refreshes across the menu bar app and supervisor.
/// The new rotating refresh token must be saved before returning access.
pub async fn active(
    g: &GithubConfig,
    key: Key,
    save: impl FnOnce(&str, &str) -> Result<(), String>,
) -> Result<(String, u64), String> {
    current(&client()?, g, key, save, now_unix()).await
}

async fn current(
    api: &dyn DeviceApi,
    g: &GithubConfig,
    key: Key,
    save: impl FnOnce(&str, &str) -> Result<(), String>,
    now: u64,
) -> Result<(String, u64), String> {
    let slug = key
        .device_app
        .as_deref()
        .filter(|s| Some(*s) == g.device_app.as_deref())
        .ok_or(WRONG_APP)?;
    let mut session = Session::read(&key.secret, slug, numeric(&g.app_id)?)?;
    if g.device_public != key.device_public
        || g.device_public != session.grant.is_some()
        || session
            .grant
            .as_ref()
            .is_some_and(|grant| !grant.matches(g))
    {
        return Err(WRONG_APP.into());
    }
    if session.expires <= now.saturating_add(300) {
        if session.refresh_until <= now {
            return Err(EXPIRED.into());
        }
        let result = api
            .post(
                "oauth/access_token",
                &[
                    ("client_id", &session.client),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &session.refresh),
                ],
            )
            .await?;
        session.ingest(result, now)?;
        save(&key.secret, &session.encoded()?)?;
    }
    // Reconfirm repository identities and privileges when loading a public
    // grant at startup or after rotation. The host caches valid access tokens.
    if let Some(grant) = &session.grant {
        grant.verify(api, &session).await?;
    }
    Ok((std::mem::take(&mut session.token), session.expires))
}

#[cfg(test)]
mod tests;
