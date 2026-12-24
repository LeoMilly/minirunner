//! GitHub App Manifest flow helpers. The local HTTP callback lives in the
//! Rust host. This module builds the manifest, checks the CSRF state, and
//! parses GitHub's conversion and installation payloads.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zeroize::Zeroizing;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::app_setup::{Owner, Plan, Registration};
use crate::config::{github_target_error, AuthMode, Config, Scope};

pub const MANIFEST_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("manifest state token is missing or is not 32 hex characters")]
    State,
    #[error("manifest target: {0}")]
    Target(String),
    #[error("{0}")]
    Message(String),
    #[error("manifest parse: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedManifest {
    pub action_url: String,
    pub manifest_json: String,
    pub start_html: String,
    pub redirect_url: String,
    pub setup_url: String,
}

pub struct CreatedApp {
    pub app_id: String,
    pub pem: Zeroizing<String>,
    pub slug: String,
    pub html_url: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubInstallation {
    pub id: String,
    pub account_login: String,
    pub target_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationMatch {
    pub installation: GithubInstallation,
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalRoute {
    Start,
    Setup,
    Callback { code: String, state: String },
    NotFound,
}

pub fn is_state_token(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub fn generate_state() -> Result<String, ManifestError> {
    let mut bytes = [0u8; 16];
    let mut file = std::fs::File::open("/dev/urandom")
        .map_err(|err| ManifestError::Message(format!("state token: {err}")))?;
    file.read_exact(&mut bytes)
        .map_err(|err| ManifestError::Message(format!("state token: {err}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn states_match(expected: &str, got: &str) -> bool {
    if !is_state_token(expected) || expected.len() != got.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in expected.bytes().zip(got.bytes()) {
        diff |= left ^ right;
    }
    diff == 0
}

pub fn default_permissions(scope: Scope) -> serde_json::Value {
    match scope {
        Scope::Org => serde_json::json!({
            "organization_self_hosted_runners": "write",
            "organization_administration": "read",
            "actions": "read",
            "variables": "write",
            "metadata": "read"
        }),
        Scope::Repo => serde_json::json!({
            "administration": "write",
            "actions": "read",
            "variables": "write",
            "metadata": "read"
        }),
    }
}

pub fn github_new_app_url(
    scope: Scope,
    target: &str,
    state: &str,
) -> Result<String, ManifestError> {
    if let Some(err) = github_target_error(scope, target) {
        return Err(ManifestError::Target(err));
    }
    registration_url((scope == Scope::Org).then_some(target), state)
}

fn registration_url(org: Option<&str>, state: &str) -> Result<String, ManifestError> {
    if !is_state_token(state) {
        return Err(ManifestError::State);
    }
    match org {
        Some(login) if crate::config::is_github_login(login) => Ok(format!(
            "https://github.com/organizations/{login}/settings/apps/new?state={state}"
        )),
        Some(_) => Err(ManifestError::Target("Invalid organization login.".into())),
        None => Ok(format!(
            "https://github.com/settings/apps/new?state={state}"
        )),
    }
}

pub fn prepare_manifest(
    scope: Scope,
    target: &str,
    port: u16,
    state: &str,
) -> Result<PreparedManifest, ManifestError> {
    app_form(
        github_new_app_url(scope, target, state)?,
        port,
        default_permissions(scope),
    )
}

fn app_form(
    action_url: String,
    port: u16,
    permissions: serde_json::Value,
) -> Result<PreparedManifest, ManifestError> {
    if port == 0 {
        return Err(ManifestError::Message(
            "callback port is not bound yet".into(),
        ));
    }
    let base = format!("http://127.0.0.1:{port}");
    let redirect_url = format!("{base}/callback");
    let setup_url = format!("{base}/setup");
    let manifest = serde_json::json!({
        // An App name outlives the login. Never publish a fragment of its CSRF secret.
        "name": format!("MiniRunner {}", &generate_state()?[..10]),
        "url": "https://github.com",
        "description": "MiniRunner manages private self-hosted GitHub Actions runners on this Mac. After you create the app, install it only on your private organization or repository.",
        "public": false,
        "redirect_url": redirect_url,
        "setup_url": setup_url,
        "setup_on_update": false,
        "request_oauth_on_install": false,
        "hook_attributes": {"active":false},
        "default_permissions": permissions,
        "default_events": []
    });
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|err| ManifestError::Message(err.to_string()))?;
    let start_html = start_page_html(&action_url, &manifest_json);
    Ok(PreparedManifest {
        action_url,
        manifest_json,
        start_html,
        redirect_url,
        setup_url,
    })
}

pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn start_page_html(action_url: &str, manifest_json: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>MiniRunner</title>
<style>
:root {{ color-scheme:light dark; font:16px/1.6 system-ui }}
body {{ margin:16vh auto; max-width:27em; padding:1.5em }}
h1 {{ font-size:19px; letter-spacing:-.4px }}
</style>
</head>
<body>
<h1>MiniRunner</h1>
<p>Opening GitHub…</p><p lang="ko">GitHub로 이동합니다…</p>
<form id="minirunner-manifest" method="post" action="{action}">
<textarea hidden name="manifest">{manifest}</textarea>
<noscript><button type="submit">Continue to GitHub</button></noscript>
</form>
<script>document.getElementById("minirunner-manifest").submit();</script>
</body>
</html>
"#,
        action = html_escape(action_url),
        manifest = html_escape(manifest_json),
    )
}

/// The browser completes the installation. Selection and approval stay in
/// MiniRunner. Keep this page self-contained and independent of callback data.
pub fn setup_page_html() -> &'static str {
    r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>MiniRunner</title>
<style>
:root { color-scheme:light dark; font:16px/1.6 -apple-system,system-ui,sans-serif;
  --bg:#f5f7fb; --card:#fff; --ink:#182134; --muted:#53627a; --line:#dce2ed }
@media (prefers-color-scheme:dark) {
  :root { --bg:#101218; --card:#1a1d26; --ink:#f3f6fc; --muted:#a9b4ca; --line:#303646 }
}
body { background:var(--bg); color:var(--ink); margin:0; min-height:100svh; display:grid; place-items:center }
main { max-width:25em; margin:1em; padding:2em; background:var(--card); border:1px solid var(--line); border-radius:18px }
header { display:flex; align-items:center; gap:10px; font-size:18px; font-weight:700 }
span { display:grid; place-items:center; color:white; border-radius:10px; width:34px; height:34px; background:linear-gradient(135deg,#168de9,#635be9) }
h1,h2 { font-size:20px; letter-spacing:-.45px; margin:1.3em 0 .35em }
h2 { border-top:1px solid var(--line); padding-top:1.1em }
p { color:var(--muted); margin:0; word-break:keep-all }
</style>
</head>
<body>
<main>
<header><span aria-hidden="true">✓</span> MiniRunner</header>
<h1>Return to MiniRunner</h1>
<p>Review your selected repositories in the app or terminal. Runners start after you approve. You can close this tab.</p>
<section lang="ko"><h2>MiniRunner로 돌아가세요</h2>
<p>앱이나 터미널에서 선택한 저장소를 검토하고 승인하면 러너가 시작됩니다. 이 탭은 닫아도 됩니다.</p></section>
</main>
</body>
</html>
"#
}

pub fn callback_ok_html() -> &'static str {
    r#"<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8"><title>MiniRunner</title></head>
<body>
<p>GitHub created the app. Return to MiniRunner, install it on the private target, and MiniRunner will store the private key in the Keychain.</p>
</body>
</html>
"#
}

pub fn callback_error_html(message: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8"><title>MiniRunner</title></head>
<body>
<p>{}</p>
</body>
</html>
"#,
        html_escape(message)
    )
}

pub fn http_response(status: u16, content_type: &str, body: &str) -> String {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    )
}

pub fn route_request(raw: &str) -> Result<LocalRoute, ManifestError> {
    let line = raw.lines().next().unwrap_or("").trim();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" || target.is_empty() {
        return Err(ManifestError::Message(
            "the local callback only accepts GET".into(),
        ));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match path {
        "/start" => Ok(LocalRoute::Start),
        "/setup" => Ok(LocalRoute::Setup),
        "/callback" => {
            let query = parse_query(query)?;
            let code = query.get("code").cloned().unwrap_or_default();
            let state = query.get("state").cloned().unwrap_or_default();
            if code.is_empty() || state.is_empty() {
                return Err(ManifestError::Message(
                    "callback is missing code or state".into(),
                ));
            }
            Ok(LocalRoute::Callback { code, state })
        }
        _ => Ok(LocalRoute::NotFound),
    }
}

fn parse_query(query: &str) -> Result<BTreeMap<String, String>, ManifestError> {
    let mut map = BTreeMap::new();
    if query.is_empty() {
        return Ok(map);
    }
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if map
            .insert(percent_decode(key), percent_decode(value))
            .is_some()
        {
            return Err(ManifestError::Message("ambiguous callback".into()));
        }
    }
    Ok(map)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn validate_manifest_code(code: &str) -> Result<(), ManifestError> {
    if (8..=200).contains(&code.len())
        && code
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        Ok(())
    } else {
        Err(ManifestError::Message(
            "manifest code has an unexpected shape".into(),
        ))
    }
}

pub fn install_url(slug: &str) -> String {
    format!("https://github.com/apps/{slug}/installations/new")
}

pub fn parse_conversion(body: &str) -> Result<CreatedApp, ManifestError> {
    // Ignore client secrets and webhook credentials without copying them into a JSON tree.
    #[derive(Deserialize)]
    struct Conversion {
        id: serde_json::Value,
        slug: String,
        html_url: Option<String>,
        name: Option<String>,
        public: Option<bool>,
        pem: String,
    }
    let value: Conversion = serde_json::from_str(body)
        .map_err(|_| ManifestError::Parse("invalid manifest conversion".into()))?;
    let pem = Zeroizing::new(value.pem);
    if value.public == Some(true) {
        return Err(ManifestError::Parse("expected a private GitHub App".into()));
    }
    let app_id = json_id(&value.id)
        .filter(|id| crate::app_setup::numeric(id).is_ok())
        .ok_or_else(|| ManifestError::Parse("id missing".into()))?;
    if !pem.contains("PRIVATE KEY") {
        return Err(ManifestError::Parse(
            "private key is missing from the conversion response".into(),
        ));
    }
    let slug = value.slug;
    if !crate::app_setup::device::valid_slug(&slug) {
        return Err(ManifestError::Parse("invalid app slug".into()));
    }
    let html_url = value
        .html_url
        .filter(|url| url.starts_with("https://"))
        .unwrap_or_else(|| format!("https://github.com/apps/{slug}"));
    let name = value.name.unwrap_or_else(|| "MiniRunner".into());
    Ok(CreatedApp {
        app_id,
        pem,
        slug,
        html_url,
        name,
    })
}

pub async fn exchange_manifest_code(code: &str) -> Result<CreatedApp, ManifestError> {
    validate_manifest_code(code)?;
    let client = reqwest::Client::builder()
        .user_agent("MiniRunner/0.1")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| ManifestError::Message("Manifest exchange failed".into()))?;
    let url = format!("https://api.github.com/app-manifests/{code}/conversions");
    let response = client
        .post(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| ManifestError::Message("Manifest exchange failed".into()))?;
    let status = response.status().as_u16();
    let body = Zeroizing::new(
        response
            .text()
            .await
            .map_err(|_| ManifestError::Message("Manifest exchange failed".into()))?,
    );
    if status >= 300 {
        return Err(ManifestError::Message(format!(
            "GitHub manifest exchange returned HTTP {status}"
        )));
    }
    parse_conversion(&body)
}

pub fn parse_installations(body: &str) -> Result<Vec<GithubInstallation>, ManifestError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| ManifestError::Parse(err.to_string()))?;
    let items = if let Some(items) = value.as_array() {
        items
    } else if let Some(items) = value.get("installations").and_then(|item| item.as_array()) {
        items
    } else {
        return Err(ManifestError::Parse(
            "installations payload was not a list".into(),
        ));
    };
    let mut parsed = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(json_id) else {
            continue;
        };
        let account_login = item
            .get("account")
            .and_then(|account| account.get("login"))
            .and_then(|login| login.as_str())
            .unwrap_or("")
            .to_string();
        let target_type = item
            .get("target_type")
            .and_then(|kind| kind.as_str())
            .or_else(|| {
                item.get("account")
                    .and_then(|account| account.get("type"))
                    .and_then(|kind| kind.as_str())
            })
            .unwrap_or("")
            .to_string();
        parsed.push(GithubInstallation {
            id,
            account_login,
            target_type,
        });
    }
    Ok(parsed)
}

pub fn select_installation(
    installations: &[GithubInstallation],
    scope: Scope,
    target: &str,
) -> Option<InstallationMatch> {
    let wanted = match scope {
        Scope::Org => target.trim(),
        Scope::Repo => target.split('/').next().unwrap_or(target).trim(),
    };
    if wanted.is_empty() {
        return None;
    }
    if let Some(installation) = installations
        .iter()
        .find(|item| item.account_login.eq_ignore_ascii_case(wanted))
    {
        return Some(InstallationMatch {
            installation: installation.clone(),
            exact: true,
        });
    }
    if installations.len() == 1 {
        return Some(InstallationMatch {
            installation: installations[0].clone(),
            exact: false,
        });
    }
    None
}

pub fn apply_created_app(config: &mut Config, scope: Scope, target: &str, app_id: &str) {
    config.github.scope = scope;
    config.github.target = target.to_string();
    config.github.auth_mode = AuthMode::GithubApp;
    config.github.fixed = None;
    config.github.app_id = app_id.to_string();
    config.github.private_repos_only = true;
}

pub fn apply_installation(config: &mut Config, installation_id: &str) -> Result<(), ManifestError> {
    if installation_id.is_empty() || !installation_id.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(ManifestError::Message(
            "installation id must be numeric".into(),
        ));
    }
    config.github.installation_id = installation_id.to_string();
    Ok(())
}

fn json_id(value: &serde_json::Value) -> Option<String> {
    if let Some(id) = value.as_u64() {
        return Some(id.to_string());
    }
    if let Some(id) = value.as_i64() {
        if id >= 0 {
            return Some(id.to_string());
        }
    }
    value.as_str().and_then(|text| {
        if !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()) {
            Some(text.to_string())
        } else {
            None
        }
    })
}

pub async fn private_repositories(token: &str) -> Result<Vec<String>, String> {
    accessible_repositories(token, None).await
}

pub async fn accessible_repositories(
    token: &str,
    device_installation: Option<u64>,
) -> Result<Vec<String>, String> {
    let path = device_installation.map_or_else(
        || "installation".to_owned(),
        |id| format!("user/installations/{id}"),
    );
    let client = reqwest::Client::builder()
        .user_agent("MiniRunner")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    for page in 1.. {
        let data: serde_json::Value = client
            .get(format!(
                "https://api.github.com/{path}/repositories?per_page=100&page={page}"
            ))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let batch = data["repositories"]
            .as_array()
            .ok_or("Missing repository list")?;
        for r in batch {
            if r["private"] == true && r["visibility"] == "private" && r["archived"] != true {
                if let Some(name) = r["full_name"].as_str() {
                    names.push(name.to_string());
                }
            }
        }
        if batch.len() < 100 {
            break;
        }
    }
    names.sort();
    if names.is_empty() {
        return Err("Install on at least one private repository.".into());
    }
    Ok(names)
}

fn reviewed_manifest(plan: &Plan, port: u16, state: &str) -> Result<PreparedManifest, String> {
    plan.validate()?;
    let url = registration_url(plan.organization.then_some(plan.owner()), state)
        .map_err(|e| e.to_string())?;
    app_form(url, port, plan.permissions()).map_err(|e| e.to_string())
}

fn quick_manifest(
    owner: &Registration,
    port: u16,
    state: &str,
) -> Result<PreparedManifest, String> {
    let org = match &owner.owner {
        Owner::Personal => None,
        Owner::Organization(login) => Some(login.as_str()),
    };
    let url = registration_url(org, state).map_err(|e| e.to_string())?;
    app_form(url, port, owner.permissions()).map_err(|e| e.to_string())
}

/// A hint from the local UI can end the browser wait. The GitHub API remains
/// the sole authority for the installation ID, owner and repository selection.
#[derive(Clone)]
pub struct PendingInstallation {
    url: String,
    check: Arc<AtomicBool>,
}

impl PendingInstallation {
    pub fn for_app(slug: &str) -> Result<Self, String> {
        if !crate::app_setup::device::valid_slug(slug) {
            return Err("Invalid GitHub App name.".into());
        }
        Ok(Self {
            url: install_url(slug),
            check: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn check_now(&self) {
        self.check.store(true, Ordering::Relaxed);
    }
}

pub fn connect(
    owner: &Registration,
    cancel: &AtomicBool,
) -> Result<crate::app_setup::Candidate, String> {
    connect_with_progress(owner, cancel, |_| {})
}

pub fn connect_with_progress(
    owner: &Registration,
    cancel: &AtomicBool,
    created: impl FnOnce(PendingInstallation),
) -> Result<crate::app_setup::Candidate, String> {
    register(
        |port, state| quick_manifest(owner, port, state),
        cancel,
        created,
    )
}

/// Called only from the reviewed registration action on a dedicated setup thread.
pub fn login(plan: &Plan) -> Result<crate::app_setup::Candidate, String> {
    register(
        |port, state| reviewed_manifest(plan, port, state),
        &AtomicBool::new(false),
        |_| {},
    )
}

fn register(
    form: impl FnOnce(u16, &str) -> Result<PreparedManifest, String>,
    cancel: &AtomicBool,
    created: impl FnOnce(PendingInstallation),
) -> Result<crate::app_setup::Candidate, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    register_with(
        form,
        cancel,
        created,
        |url| {
            let status = std::process::Command::new("/usr/bin/open")
                .arg(url)
                .status()
                .map_err(|_| "Could not open GitHub".to_owned())?;
            if status.success() {
                Ok(())
            } else {
                Err("Could not open GitHub".into())
            }
        },
        |code| {
            runtime
                .block_on(exchange_manifest_code(code))
                .map_err(|e| e.to_string())
        },
    )
}

fn register_with(
    form: impl FnOnce(u16, &str) -> Result<PreparedManifest, String>,
    cancel: &AtomicBool,
    created: impl FnOnce(PendingInstallation),
    open: impl FnOnce(&str) -> Result<(), String>,
    exchange: impl Fn(&str) -> Result<CreatedApp, String>,
) -> Result<crate::app_setup::Candidate, String> {
    use crate::app_setup::{Candidate, Key};
    use std::{
        io::Write,
        net::TcpListener,
        time::{Duration, Instant},
    };
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let state = generate_state().map_err(|e| e.to_string())?;
    let html = form(port, &state)?.start_html;
    let path = format!("/start/{}", generate_state().map_err(|e| e.to_string())?);
    if cancel.load(Ordering::Relaxed) {
        return Err("GitHub setup canceled.".into());
    }
    open(&format!("http://127.0.0.1:{port}{path}"))?;
    let deadline = Instant::now() + Duration::from_secs(MANIFEST_TIMEOUT_SECS);
    let mut pending: Option<PendingInstallation> = None;
    let mut on_create = Some(created);
    let mut app = None;
    while Instant::now() < deadline {
        if cancel.load(Ordering::Relaxed) {
            return Err("GitHub setup canceled.".into());
        }
        if pending
            .as_ref()
            .is_some_and(|p| p.check.load(Ordering::Relaxed))
        {
            break;
        }
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(75));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut bytes = vec![];
        let mut buf = [0; 2048];
        while bytes.len() < 16384 && !bytes.windows(4).any(|b| b == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
            }
        }
        let raw = String::from_utf8_lossy(&bytes);
        if !raw
            .lines()
            .any(|line| line.eq_ignore_ascii_case(&format!("Host: 127.0.0.1:{port}")))
        {
            continue;
        }
        let mut reply = |body: &str| {
            let _ = stream.write_all(http_response(200, "text/html", body).as_bytes());
        };
        if app.is_none() && raw.starts_with(&format!("GET {path} HTTP/")) {
            reply(&html);
            continue;
        }
        match route_request(&raw) {
            Ok(LocalRoute::Callback { code, state: got })
                if app.is_none() && states_match(&state, &got) =>
            {
                let created = exchange(&code)?;
                let installation = PendingInstallation::for_app(&created.slug)?;
                let url = installation.url();
                let _ = stream.write_all(format!(
                    "HTTP/1.1 303 See Other\r\nLocation: {url}\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                ).as_bytes());
                if let Some(notify) = on_create.take() {
                    notify(installation.clone());
                }
                pending = Some(installation);
                app = Some(created);
            }
            Ok(LocalRoute::Setup) if app.is_some() => {
                reply(setup_page_html());
                break;
            }
            _ => reply("Invalid MiniRunner callback."),
        }
    }
    // Installation approval can take longer than the callback window. Once
    // GitHub issued the key, keep it in memory for the normal verification retry.
    let created = app.ok_or("GitHub setup timed out. Retry in MiniRunner.")?;
    Ok(Candidate {
        app_id: created.app_id,
        installation_id: None,
        key: Key::new(created.pem),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "00112233445566778899aabbccddeeff";

    #[test]
    fn loopback_requires_the_secret_and_never_trusts_the_browser_installation_id() {
        use std::{io::Write, net::TcpStream, sync::mpsc, thread, time::Duration};
        for manual in [false, true] {
            let (opened, browser) = mpsc::channel();
            let (created, progress) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancel);
            let worker = thread::spawn(move || {
                register_with(
                    |port, state| {
                        quick_manifest(
                            &Registration {
                                owner: Owner::Personal,
                                free_pool: None,
                                github_auto: false,
                            },
                            port,
                            state,
                        )
                    },
                    &stop,
                    |pending| created.send(pending).unwrap(),
                    |url| {
                        opened.send(url.to_owned()).unwrap();
                        Ok(())
                    },
                    |code| {
                        assert_eq!(code, "example-code");
                        parse_conversion(r#"{"id":42,"slug":"minirunner-test","pem":"PRIVATE KEY placeholder","client_secret":"ignored"}"#)
                            .map_err(|e| e.to_string())
                    },
                )
            });
            let timeout = Duration::from_secs(5);
            let url = browser.recv_timeout(timeout).unwrap();
            let (host, path) = url
                .strip_prefix("http://127.0.0.1:")
                .unwrap()
                .split_once('/')
                .unwrap();
            let host = format!("127.0.0.1:{host}");
            let get = |path: &str| {
                let mut socket = TcpStream::connect(&host).unwrap();
                socket.set_read_timeout(Some(timeout)).unwrap();
                write!(socket, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
                let mut response = String::new();
                socket.read_to_string(&mut response).unwrap();
                response
            };
            assert!(!get("/start").contains("manifest"));
            assert!(!get("/setup?installation_id=123").contains("Return to MiniRunner"));
            let start = get(&format!("/{path}"));
            assert!(start.contains("Cache-Control: no-store"));
            assert!(start.contains("https://github.com/settings/apps/new?state="));
            let state = start
                .split_once("new?state=")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            assert!(is_state_token(state));
            let callback = format!("/callback?code=example-code&state={state}");
            assert!(!get(&format!("{callback}0")).contains("Location:"));
            assert!(!get(&format!("{callback}&state={state}")).contains("Location:"));
            let redirect = get(&callback);
            let pending = progress.recv_timeout(timeout).unwrap();
            assert_eq!(
                pending.url(),
                "https://github.com/apps/minirunner-test/installations/new"
            );
            assert!(redirect.starts_with("HTTP/1.1 303"));
            assert!(redirect.contains(&format!("Location: {}", pending.url())));
            assert!(!redirect.contains("PRIVATE KEY"));
            assert!(!get(&callback).contains("Location:"));
            if manual {
                pending.check_now();
            } else {
                let done = get("/setup?installation_id=123&setup_action=install");
                assert!(done.contains("Return to MiniRunner"));
                assert!(!done.contains("PRIVATE KEY"));
            }
            let candidate = worker.join().unwrap().unwrap();
            assert_eq!(candidate.app_id, "42");
            assert_eq!(candidate.installation_id, None);
        }
    }

    #[test]
    fn canceled_registration_never_opens_a_browser_and_public_conversions_are_rejected() {
        let result = register_with(
            |port, state| {
                quick_manifest(
                    &Registration {
                        owner: Owner::Personal,
                        free_pool: None,
                        github_auto: false,
                    },
                    port,
                    state,
                )
            },
            &AtomicBool::new(true),
            |_| panic!(),
            |_| panic!(),
            |_| panic!(),
        );
        assert!(result.is_err());
        assert!(PendingInstallation::for_app("name/other").is_err());
        assert!(parse_conversion(
            r#"{"id":42,"slug":"minirunner-test","public":true,"pem":"PRIVATE KEY placeholder"}"#
        )
        .is_err());
    }

    #[test]
    fn quick_form_never_asks_for_variables_or_organization_runner_permissions() {
        for org in [Owner::Personal, Owner::Organization("acme".into())] {
            let m = quick_manifest(
                &Registration {
                    owner: org.clone(),
                    free_pool: None,
                    github_auto: false,
                },
                8123,
                STATE,
            )
            .unwrap();
            assert_eq!(
                m.action_url.contains("/organizations/acme/"),
                org != Owner::Personal
            );
            let data: serde_json::Value = serde_json::from_str(&m.manifest_json).unwrap();
            assert_eq!(
                data["default_permissions"],
                serde_json::json!({
                    "actions": "read", "metadata": "read", "administration": "write"
                })
            );
            assert_eq!(data["public"], false);
            assert_eq!(data["hook_attributes"]["active"], false);
            assert_eq!(data["default_events"], serde_json::json!([]));
            assert_eq!(data["request_oauth_on_install"], false);
            assert!(data.get("callback_urls").is_none());
            assert!(!m.manifest_json.contains(STATE));
            assert_ne!(data["name"], format!("MiniRunner {}", &STATE[..6]));
            assert_eq!(data["setup_url"], "http://127.0.0.1:8123/setup");
        }
        assert!(quick_manifest(
            &Registration {
                owner: Owner::Organization("evil/target".into()),
                free_pool: None,
                github_auto: false
            },
            8123,
            STATE
        )
        .is_err());
        assert!(quick_manifest(
            &Registration {
                owner: Owner::Personal,
                free_pool: None,
                github_auto: false
            },
            8123,
            "bad"
        )
        .is_err());
    }

    #[test]
    fn org_manifest_posts_to_the_organization_form_with_runner_permissions() {
        let prepared = prepare_manifest(Scope::Org, "acme", 43123, STATE).unwrap();
        assert_eq!(
            prepared.action_url,
            format!("https://github.com/organizations/acme/settings/apps/new?state={STATE}")
        );
        assert_eq!(prepared.redirect_url, "http://127.0.0.1:43123/callback");
        assert_eq!(prepared.setup_url, "http://127.0.0.1:43123/setup");
        let manifest: serde_json::Value = serde_json::from_str(&prepared.manifest_json).unwrap();
        assert_eq!(manifest["public"], false);
        assert_eq!(manifest["redirect_url"], prepared.redirect_url);
        assert_eq!(manifest["setup_url"], prepared.setup_url);
        assert_eq!(
            manifest["default_permissions"],
            default_permissions(Scope::Org)
        );
        assert_eq!(
            manifest["default_permissions"]["organization_self_hosted_runners"],
            "write"
        );
        assert_eq!(
            manifest["default_permissions"]["organization_administration"],
            "read"
        );
        assert!(manifest["default_permissions"]
            .get("administration")
            .is_none());
        assert!(prepared
            .start_html
            .contains(&format!("action=\"{}\"", prepared.action_url)));
        assert!(prepared.start_html.contains("name=\"manifest\""));
        assert!(prepared.start_html.contains("submit()"));
        assert!(prepared
            .manifest_json
            .contains("private organization or repository"));
    }

    #[test]
    fn repo_manifest_uses_repository_permissions_and_the_user_settings_url() {
        let prepared = prepare_manifest(Scope::Repo, "acme/private-web", 9, STATE).unwrap();
        assert_eq!(
            prepared.action_url,
            format!("https://github.com/settings/apps/new?state={STATE}")
        );
        let manifest: serde_json::Value = serde_json::from_str(&prepared.manifest_json).unwrap();
        assert_eq!(manifest["default_permissions"]["administration"], "write");
        assert_eq!(manifest["default_permissions"]["variables"], "write");
        assert_eq!(manifest["default_permissions"]["actions"], "read");
        assert_eq!(manifest["default_permissions"]["metadata"], "read");
        assert!(manifest["default_permissions"]
            .get("organization_self_hosted_runners")
            .is_none());
        assert!(prepare_manifest(Scope::Repo, "acme", 9, STATE).is_err());
        assert!(prepare_manifest(Scope::Org, "acme/private-web", 9, STATE).is_err());
        assert!(prepare_manifest(Scope::Org, "acme", 0, STATE).is_err());
        assert!(prepare_manifest(Scope::Org, "acme", 9, "short").is_err());
    }

    #[test]
    fn start_page_escapes_markup_inside_the_manifest() {
        let html = start_page_html(
            "https://github.com/settings/apps/new?state=abc",
            "</textarea><script>alert(1)</script>",
        );
        assert!(!html.contains("</textarea><script>"));
        assert!(html.contains("&lt;/textarea&gt;&lt;script&gt;"));
        assert_eq!(
            callback_error_html("<b>bad</b>")
                .matches("&lt;b&gt;")
                .count(),
            1
        );
    }

    #[test]
    fn browser_confirmation_is_self_contained_and_requires_local_approval() {
        let page = setup_page_html();
        assert!(page.contains("after you approve") && page.contains("검토하고 승인"));
        assert!(!page.contains("http") && !page.contains("<script"));
        assert!(!page.contains("code=") && !page.contains("state="));
        let response = http_response(200, "text/html", page);
        assert!(response.contains(&format!("Content-Length: {}", page.len())));
        assert!(response.contains("Cache-Control: no-store"));
    }

    #[test]
    fn callback_route_checks_code_and_state() {
        let raw = format!(
            "GET /callback?state={STATE}&code=abc%2Fdef-12345678 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        match route_request(&raw).unwrap() {
            LocalRoute::Callback { code, state } => {
                assert_eq!(code, "abc/def-12345678");
                assert!(states_match(STATE, &state));
            }
            other => panic!("unexpected route {other:?}"),
        }
        assert!(matches!(
            route_request("GET /start HTTP/1.1\r\n\r\n").unwrap(),
            LocalRoute::Start
        ));
        assert!(matches!(
            route_request("GET /setup HTTP/1.1\r\n\r\n").unwrap(),
            LocalRoute::Setup
        ));
        assert!(matches!(
            route_request("GET /favicon.ico HTTP/1.1\r\n\r\n").unwrap(),
            LocalRoute::NotFound
        ));
        assert!(route_request("POST /callback HTTP/1.1\r\n\r\n").is_err());
        assert!(!states_match(STATE, "00112233445566778899aabbccddeefe"));
        assert!(!states_match("nope", STATE));
        let state = generate_state().unwrap();
        assert!(is_state_token(&state));
        assert!(states_match(&state, &state));
    }

    #[test]
    fn conversion_response_keeps_the_key_id_and_slug_only() {
        let body = r#"{
            "id": 4242,
            "slug": "minirunner-ab12cd",
            "name": "MiniRunner ab12cd",
            "html_url": "https://github.com/apps/minirunner-ab12cd",
            "client_id": "Iv1.example",
            "client_secret": "do-not-store",
            "pem": "-----BEGIN RSA PRIVATE KEY-----\nMIIB\n-----END RSA PRIVATE KEY-----\n",
            "owner": {"login": "acme"}
        }"#;
        let created = parse_conversion(body).unwrap();
        assert_eq!(created.app_id, "4242");
        assert_eq!(created.slug, "minirunner-ab12cd");
        assert!(created.pem.contains("BEGIN RSA PRIVATE KEY"));
        assert!(!created.pem.contains("do-not-store"));
        assert_eq!(
            install_url(&created.slug),
            "https://github.com/apps/minirunner-ab12cd/installations/new"
        );
        assert!(parse_conversion(r#"{"id":1,"slug":"ok","pem":"not a key"}"#).is_err());
        validate_manifest_code("abc12345").unwrap();
        assert!(validate_manifest_code("short").is_err());
        assert!(validate_manifest_code("bad code!!").is_err());
    }

    #[test]
    fn installation_list_matches_the_org_or_repo_owner() {
        let body = r#"[
            {"id": 55, "account": {"login": "Acme", "type": "Organization"}, "target_type": "Organization"},
            {"id": "77", "account": {"login": "other", "type": "User"}, "target_type": "User"}
        ]"#;
        let installations = parse_installations(body).unwrap();
        let matched = select_installation(&installations, Scope::Org, "acme").unwrap();
        assert!(matched.exact);
        assert_eq!(matched.installation.id, "55");
        let repo = select_installation(&installations, Scope::Repo, "acme/private-web").unwrap();
        assert!(repo.exact);
        assert_eq!(repo.installation.id, "55");
        assert!(select_installation(&installations, Scope::Org, "missing").is_none());
        let only = vec![GithubInstallation {
            id: "9".into(),
            account_login: "solo".into(),
            target_type: "Organization".into(),
        }];
        let fallback = select_installation(&only, Scope::Org, "acme").unwrap();
        assert!(!fallback.exact);
        assert_eq!(fallback.installation.id, "9");

        let mut config = Config::default();
        apply_created_app(&mut config, Scope::Repo, "acme/private-web", "4242");
        apply_installation(&mut config, "55").unwrap();
        assert_eq!(config.github.auth_mode, AuthMode::GithubApp);
        assert_eq!(config.github.app_id, "4242");
        assert_eq!(config.github.installation_id, "55");
        assert_eq!(config.github.target, "acme/private-web");
        assert!(config.github.private_repos_only);
        assert!(apply_installation(&mut config, "nope").is_err());
    }
}

#[test]
fn reviewed_form_separates_owner_and_runner_scope() {
    let mut plan = crate::app_setup::Plan {
        organization: true,
        repositories: vec!["acme/web".into()],
        free_pool: None,
        github_auto: false,
        hybrid: false,
        publish: false,
        billing: false,
        blacksmith: false,
    };
    for org in [true, false] {
        plan.organization = org;
        let m = reviewed_manifest(&plan, 4123, "0123456789abcdef0123456789abcdef").unwrap();
        assert_eq!(m.action_url.contains("/organizations/acme/"), org);
        let data: serde_json::Value = serde_json::from_str(&m.manifest_json).unwrap();
        assert_eq!(
            data["default_permissions"],
            serde_json::json!({"administration":"write","actions":"read","metadata":"read"})
        );
        assert_eq!(data["public"], false);
        assert_eq!(data["hook_attributes"]["active"], false);
        assert!(!m.start_html.contains("organization_self_hosted_runners"));
    }
}
