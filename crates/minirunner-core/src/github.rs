//! Outbound GitHub client. Routing tests use [`MockGithub`] or a scripted transport
//! so no credentials or network are required.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::Scope;
use crate::timeutil::{now_unix, parse_iso8601_unix};

mod org_plan;

#[derive(Debug, Error)]
pub enum GithubError {
    #[error("missing GitHub credentials in the keychain")]
    MissingCredentials,
    #[error("github auth: {0}")]
    Auth(String),
    #[error("github transport: {0}")]
    Transport(String),
    #[error("github API {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("github parse: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpsertOutcome {
    Created,
    Updated,
}

impl UpsertOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BillingUsage {
    Available {
        gross_amount: Option<f64>,
        net_amount: Option<f64>,
        used_minutes: f64,
        included_minutes: f64,
        percent: f64,
    },
    Unavailable {
        reason: String,
    },
}

impl Default for BillingUsage {
    fn default() -> Self {
        Self::Unavailable {
            reason: "billing has not been fetched".into(),
        }
    }
}

impl BillingUsage {
    pub fn percent(&self) -> Option<f64> {
        match self {
            Self::Available { percent, .. } => Some(*percent),
            Self::Unavailable { .. } => None,
        }
    }

    pub fn note(&self) -> Option<String> {
        match self {
            Self::Available { .. } => None,
            Self::Unavailable { reason } => Some(reason.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JitRequest {
    pub name: String,
    pub labels: Vec<String>,
    pub runner_group_id: u64,
    pub work_folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct JitConfig {
    pub encoded_jit_config: String,
    pub runner_id: Option<u64>,
    pub runner_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteJob {
    pub id: String,
    pub label: String,
    pub created_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub id: u64,
    pub status: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobCounts {
    pub running: u32,
    pub queued: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedJobs {
    pub github: JobCounts,
    pub blacksmith: JobCounts,
}

#[derive(Debug)]
pub struct QueueSample {
    pub local: usize,
    /// A partial scan can establish demand, but cannot establish available slots.
    pub hosted: Option<HostedJobs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubEndpoint {
    pub scope: Scope,
    pub target: String,
}

impl GithubEndpoint {
    pub fn new(scope: Scope, target: impl Into<String>) -> Self {
        Self {
            scope,
            target: target.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub body: Option<String>,
    pub bearer_override: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

#[async_trait]
pub trait HttpTransport: Send + Sync {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, GithubError>;
}

#[async_trait]
pub trait GithubApi: Send + Sync {
    async fn generate_jitconfig(&self, request: &JitRequest) -> Result<JitConfig, GithubError>;
    async fn upsert_variable(&self, name: &str, value: &str) -> Result<UpsertOutcome, GithubError>;
    async fn billing_usage(&self, year: i32, month: u32) -> Result<BillingUsage, GithubError>;
    async fn list_recent_jobs(&self) -> Result<Vec<RemoteJob>, GithubError>;
}

pub fn jitconfig_url(scope: Scope, target: &str) -> String {
    match scope {
        Scope::Org => {
            format!("https://api.github.com/orgs/{target}/actions/runners/generate-jitconfig")
        }
        Scope::Repo => {
            format!("https://api.github.com/repos/{target}/actions/runners/generate-jitconfig")
        }
    }
}

pub fn variable_url(scope: Scope, target: &str, name: &str) -> String {
    match scope {
        Scope::Org => format!("https://api.github.com/orgs/{target}/actions/variables/{name}"),
        Scope::Repo => format!("https://api.github.com/repos/{target}/actions/variables/{name}"),
    }
}

pub fn variables_collection_url(scope: Scope, target: &str) -> String {
    match scope {
        Scope::Org => format!("https://api.github.com/orgs/{target}/actions/variables"),
        Scope::Repo => format!("https://api.github.com/repos/{target}/actions/variables"),
    }
}

pub fn billing_usage_url(scope: Scope, target: &str, year: i32, month: u32) -> Option<String> {
    match scope {
        Scope::Org => Some(format!(
            "https://api.github.com/organizations/{target}/settings/billing/usage/summary?year={year}&month={month}"
        )),
        Scope::Repo => None,
    }
}

pub fn recent_jobs_url(scope: Scope, target: &str) -> Option<String> {
    match scope {
        Scope::Repo => Some(format!(
            "https://api.github.com/repos/{target}/actions/runs?per_page=20"
        )),
        Scope::Org => None,
    }
}

pub fn installation_token_url(installation_id: &str) -> String {
    format!("https://api.github.com/app/installations/{installation_id}/access_tokens")
}

#[derive(Debug, Serialize)]
struct AppClaims<'a> {
    iss: &'a str,
    iat: u64,
    exp: u64,
}

pub fn mint_app_jwt(app_id: &str, private_key_pem: &str, now: u64) -> Result<String, GithubError> {
    if app_id.trim().is_empty() || private_key_pem.trim().is_empty() {
        return Err(GithubError::MissingCredentials);
    }
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_key_pem.as_bytes())
        .map_err(|err| GithubError::Auth(err.to_string()))?;
    let claims = AppClaims {
        iss: app_id,
        iat: now.saturating_sub(60),
        exp: now.saturating_add(9 * 60),
    };
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .map_err(|err| GithubError::Auth(err.to_string()))
}

pub fn parse_installation_token(body: &str) -> Result<(String, u64), GithubError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| GithubError::Parse(err.to_string()))?;
    let token = value
        .get("token")
        .and_then(|item| item.as_str())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| GithubError::Parse("installation token missing".into()))?
        .to_string();
    let expires = value
        .get("expires_at")
        .and_then(|item| item.as_str())
        .and_then(parse_iso8601_unix)
        .unwrap_or_else(|| now_unix().saturating_add(50 * 60));
    Ok((token, expires))
}

pub fn parse_jit_response(body: &str) -> Result<JitConfig, GithubError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| GithubError::Parse(err.to_string()))?;
    let encoded = value
        .get("encoded_jit_config")
        .and_then(|item| item.as_str())
        .ok_or_else(|| GithubError::Parse("encoded_jit_config missing".into()))?
        .to_string();
    let runner = value.get("runner");
    Ok(JitConfig {
        encoded_jit_config: encoded,
        runner_id: runner
            .and_then(|item| item.get("id"))
            .and_then(|item| item.as_u64()),
        runner_name: runner
            .and_then(|item| item.get("name"))
            .and_then(|item| item.as_str())
            .map(str::to_string),
    })
}

pub fn parse_billing_usage(body: &str, included_minutes: f64) -> Result<BillingUsage, GithubError> {
    if included_minutes <= 0.0 {
        return Ok(BillingUsage::Unavailable {
            reason: "included_minutes must be positive".into(),
        });
    }
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| GithubError::Parse(err.to_string()))?;
    if let Some(used) = value
        .get("total_minutes_used")
        .and_then(|item| item.as_f64())
    {
        let included = value
            .get("included_minutes")
            .and_then(|item| item.as_f64())
            .unwrap_or(included_minutes);
        if included <= 0.0 {
            return Ok(BillingUsage::Unavailable {
                reason: "included minutes is zero".into(),
            });
        }
        return Ok(BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: used,
            included_minutes: included,
            percent: used / included * 100.0,
        });
    }
    let Some(items) = value.get("usageItems").and_then(|item| item.as_array()) else {
        return Err(GithubError::Parse(
            "billing payload has neither usageItems nor total_minutes_used".into(),
        ));
    };
    // Count gross usage across the entire owner, including any discounted usage.
    // Unknown costs must never be treated as an unused allowance.
    let mut gross = Some(0.0);
    let mut used = 0.0;
    let mut net_amount = Some(0.0);

    for item in items {
        let product = item
            .get("product")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let sku = item
            .get("sku")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let unit = item
            .get("unitType")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if product.trim().is_empty() {
            return Err(GithubError::Parse("missing billing product".into()));
        }
        // Sandbox compute and memory draw on the same included amount. Only
        // Actions minutes belong in the dashboard's minutes counter.
        let kind = format!("{product} {sku}").to_ascii_lowercase();
        let actions = kind.contains("action");
        if !actions && !kind.contains("sandbox") {
            continue;
        }
        gross = gross
            .zip(item["grossAmount"].as_f64().filter(|v| *v >= 0.0))
            .map(|(sum, charge)| sum + charge);
        net_amount = net_amount
            .zip(item["netAmount"].as_f64().filter(|v| *v >= 0.0))
            .map(|(sum, value)| sum + value);
        if actions && (unit.to_ascii_lowercase().contains("minute") || unit.is_empty()) {
            used += item
                .get("quantity")
                .or_else(|| item.get("grossQuantity"))
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
        }
    }
    Ok(BillingUsage::Available {
        gross_amount: gross,
        net_amount,
        used_minutes: used,
        included_minutes,
        percent: used / included_minutes * 100.0,
    })
}

pub fn parse_workflow_jobs(body: &str) -> Result<Vec<RemoteJob>, GithubError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| GithubError::Parse(err.to_string()))?;
    let jobs = value
        .get("jobs")
        .and_then(|item| item.as_array())
        .cloned()
        .unwrap_or_default();
    let mut parsed = Vec::new();
    for job in jobs {
        let id = job
            .get("id")
            .and_then(|item| item.as_u64())
            .map(|id| id.to_string())
            .or_else(|| {
                job.get("id")
                    .and_then(|item| item.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let label = job
            .get("labels")
            .and_then(|item| item.as_array())
            .and_then(|labels| labels.iter().find_map(|label| label.as_str()))
            .unwrap_or("")
            .to_string();
        if id.is_empty() || label.is_empty() {
            continue;
        }
        let created = job
            .get("started_at")
            .or_else(|| job.get("created_at"))
            .and_then(|item| item.as_str())
            .and_then(parse_iso8601_unix)
            .unwrap_or(0);
        parsed.push(RemoteJob {
            id,
            label,
            created_unix: created,
        });
    }
    Ok(parsed)
}

#[derive(Debug)]
pub enum UpsertStep {
    Done(UpsertOutcome),
    Create,
    Failed { status: u16, body: String },
}

pub fn interpret_upsert_status(method: &str, status: u16, body: String) -> UpsertStep {
    match (method, status) {
        ("PATCH", 200 | 201 | 204) => UpsertStep::Done(UpsertOutcome::Updated),
        ("PATCH", 404) => UpsertStep::Create,
        ("POST", 200 | 201 | 204) => UpsertStep::Done(UpsertOutcome::Created),
        _ => UpsertStep::Failed { status, body },
    }
}

pub async fn upsert_variable<T: HttpTransport>(
    transport: &T,
    endpoint: &GithubEndpoint,
    name: &str,
    value: &str,
) -> Result<UpsertOutcome, GithubError> {
    let mut variable = serde_json::json!({ "name": name, "value": value });
    if endpoint.scope == Scope::Org {
        variable["visibility"] = "private".into();
    }
    let body = variable.to_string();
    let patch = transport
        .send(HttpRequest {
            method: "PATCH".into(),
            url: variable_url(endpoint.scope, &endpoint.target, name),
            body: Some(body.clone()),
            bearer_override: None,
        })
        .await?;
    match interpret_upsert_status("PATCH", patch.status, patch.body) {
        UpsertStep::Done(outcome) => Ok(outcome),
        UpsertStep::Create => {
            let created = transport
                .send(HttpRequest {
                    method: "POST".into(),
                    url: variables_collection_url(endpoint.scope, &endpoint.target),
                    body: Some(body),
                    bearer_override: None,
                })
                .await?;
            match interpret_upsert_status("POST", created.status, created.body.clone()) {
                UpsertStep::Done(outcome) => Ok(outcome),
                UpsertStep::Create => Err(GithubError::HttpStatus {
                    status: created.status,
                    body: created.body,
                }),
                UpsertStep::Failed { status, body } => {
                    Err(GithubError::HttpStatus { status, body })
                }
            }
        }
        UpsertStep::Failed { status, body } => Err(GithubError::HttpStatus { status, body }),
    }
}

pub struct GithubClient<T> {
    transport: T,
    endpoint: GithubEndpoint,
    included_minutes: f64,
    verify_free_plan_with_gh: bool,
}

impl<T> GithubClient<T> {
    pub fn new(transport: T, endpoint: GithubEndpoint, included_minutes: f64) -> Self {
        Self {
            transport,
            endpoint,
            included_minutes,
            verify_free_plan_with_gh: false,
        }
    }

    pub fn with_gh_plan_check(mut self, enabled: bool) -> Self {
        self.verify_free_plan_with_gh = enabled;
        self
    }
}

pub(crate) fn parse_latest_check(
    data: &serde_json::Value,
) -> Result<Option<CheckRun>, GithubError> {
    let runs = data["workflow_runs"]
        .as_array()
        .ok_or_else(|| GithubError::Parse("Missing workflow runs.".into()))?;
    let Some(run) = runs.first() else {
        return Ok(None);
    };
    let id = run["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| GithubError::Parse("Missing run ID.".into()))?;
    let status = run["conclusion"]
        .as_str()
        .or_else(|| run["status"].as_str())
        .unwrap_or("unknown");
    Ok(Some(CheckRun {
        id,
        status: status.into(),
    }))
}

impl<T: HttpTransport> GithubClient<T> {
    /// Match the configured repository again before publishing capacity or
    /// opening the workflow editor. Access may have changed since setup.
    pub async fn private_branch(&self) -> Result<String, GithubError> {
        if self.endpoint.scope != Scope::Repo {
            return Err(GithubError::Auth("Choose a private repository.".into()));
        }
        let repo = self.get(self.base()).await?;
        if repo["private"] != true
            || repo["visibility"] != "private"
            || repo["archived"] != false
            || repo["disabled"] == true
            || !repo["full_name"]
                .as_str()
                .is_some_and(|r| r.eq_ignore_ascii_case(&self.endpoint.target))
        {
            return Err(GithubError::Auth(
                "Check the selected private repository.".into(),
            ));
        }
        repo["default_branch"]
            .as_str()
            .filter(|b| !b.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| GithubError::Parse("Missing default branch.".into()))
    }

    pub async fn publish_capacity(&self, json: &str) -> Result<UpsertOutcome, GithubError> {
        self.private_branch().await?;
        self.upsert_variable(crate::router::AUTO_VARIABLE, json)
            .await
    }

    /// Only a product-wide, blocking $0 Actions budget qualifies. A SKU-specific
    /// limit or an alert does not protect every standard Linux build.
    pub async fn actions_zero_budget(&self) -> Result<bool, GithubError> {
        let owner = self
            .endpoint
            .target
            .split_once('/')
            .map(|(name, _)| name)
            .filter(|name| {
                self.endpoint.scope == Scope::Repo && crate::config::is_github_login(name)
            })
            .ok_or_else(|| {
                GithubError::Auth("Select a repository owned by the organization.".into())
            })?;
        let response = self.get(format!(
            "https://api.github.com/organizations/{owner}/settings/billing/budgets?scope=organization&per_page=100"
        )).await?;
        Ok(crate::free_pool::github_zero_budget(&response))
    }

    /// Do not overwrite a pre-existing project variable with unrelated contents.
    /// The public API has no conditional writes. Use one publisher per repository.
    pub async fn publish_runner(&self, label: &str) -> Result<(), GithubError> {
        self.publish_pool(label, None).await
    }

    pub async fn publish_pool(
        &self,
        label: &str,
        mac: Option<&crate::free_pool::MacSignal>,
    ) -> Result<(), GithubError> {
        use crate::free_pool::{MacState, BLACKSMITH, GITHUB, LOCAL, MAC_VARIABLE, VARIABLE};
        if !matches!(label, LOCAL | GITHUB | BLACKSMITH)
            || mac.is_some_and(|m| {
                !m.repo.eq_ignore_ascii_case(&self.endpoint.target)
                    || m.v != 1
                    || m.at == 0
                    || m.app == 0
                    || m.installation == 0
                    || (label != LOCAL && m.state != MacState::Online)
                    || (label == GITHUB && !m.github)
                    || (label == BLACKSMITH && !m.blacksmith)
            })
        {
            return Err(GithubError::Auth(
                "Invalid pool label or Mac signal.".into(),
            ));
        }
        self.private_branch().await?;
        let signal = async |mac: &crate::free_pool::MacSignal| {
            let raw = serde_json::to_string(mac)
                .map_err(|_| GithubError::Parse("Invalid Mac signal.".into()))?;
            self.write_pool_variable(MAC_VARIABLE, &raw, |previous| {
                mac.accepts_previous(previous)
            })
            .await
        };
        let runner = || {
            self.write_pool_variable(VARIABLE, label, |v| {
                matches!(v, LOCAL | GITHUB | BLACKSMITH)
            })
        };
        // Reclaim routing before publishing a new label on wake. On clean
        // shutdown restore the local label before handing off to the Worker.
        match mac {
            Some(m) if m.state == MacState::Offline => {
                runner().await?;
                signal(m).await
            }
            Some(m) => {
                let result = signal(m).await;
                if result.is_err() && label == LOCAL {
                    runner().await?;
                }
                result?;
                runner().await
            }
            None => runner().await,
        }
    }

    async fn write_pool_variable(
        &self,
        name: &str,
        value: &str,
        ours: impl FnOnce(&str) -> bool,
    ) -> Result<(), GithubError> {
        let url = variable_url(self.endpoint.scope, &self.endpoint.target, name);
        let (method, url) = match self.get(url.clone()).await {
            Ok(v) if v["value"] == value => return Ok(()),
            Ok(v) if v["value"].as_str().is_some_and(ours) => ("PATCH", url),
            Ok(_) => {
                return Err(GithubError::Auth(format!(
                    "{name} is already in use. Check the repository variable."
                )))
            }
            Err(GithubError::HttpStatus { status: 404, .. }) => (
                "POST",
                variables_collection_url(self.endpoint.scope, &self.endpoint.target),
            ),
            Err(e) => return Err(e),
        };
        let result = self
            .transport
            .send(HttpRequest {
                method: method.into(),
                url,
                body: Some(serde_json::json!({"name":name,"value":value}).to_string()),
                bearer_override: None,
            })
            .await?;
        if !(200..300).contains(&result.status) {
            return Err(GithubError::HttpStatus {
                status: result.status,
                body: format!("Could not set {name}."),
            });
        }
        Ok(())
    }

    pub async fn latest_check(&self) -> Result<Option<CheckRun>, GithubError> {
        let result = self
            .get(format!(
                "{}/actions/workflows/minirunner.yml/runs?per_page=1",
                self.base()
            ))
            .await;
        let data = match result {
            Err(GithubError::HttpStatus { status: 404, .. }) => return Ok(None),
            other => other?,
        };
        parse_latest_check(&data)
    }

    pub(crate) fn target(&mut self, name: &str) {
        self.endpoint.target = name.to_owned();
    }

    pub async fn queued_jobs(&self, labels: &[String]) -> Result<usize, GithubError> {
        self.queue_sample(labels).await.map(|sample| sample.local)
    }

    pub async fn queue_sample(&self, labels: &[String]) -> Result<QueueSample, GithubError> {
        self.sample_jobs(labels, false).await
    }

    pub(crate) async fn sample_jobs(
        &self,
        labels: &[String],
        accept_plain: bool,
    ) -> Result<QueueSample, GithubError> {
        use std::collections::HashSet;
        let mut runs = HashSet::new();
        let mut jobs = HashSet::new();
        let mut seen = HashSet::new();
        let mut hosted = HostedJobs::default();
        let mut complete = true;
        for status in ["queued", "in_progress"] {
            let data = self
                .get(format!(
                    "{}/actions/runs?status={status}&per_page=100",
                    self.base()
                ))
                .await?;
            let batch = data["workflow_runs"]
                .as_array()
                .ok_or_else(|| GithubError::Parse("workflow_runs missing".into()))?;
            if data["total_count"]
                .as_u64()
                .is_some_and(|n| n > batch.len() as u64)
            {
                complete = false;
            }
            for run in batch {
                if let Some(id) = run["id"].as_u64() {
                    runs.insert(id);
                } else {
                    complete = false;
                }
            }
        }
        // Bound each scan. Rotate through large backlogs across subsequent scans.
        complete &= runs.len() <= 8;
        for id in runs.into_iter().take(8) {
            for page in 1..=3 {
                let data = self
                    .get(format!(
                        "{}/actions/runs/{id}/jobs?per_page=100&page={page}",
                        self.base()
                    ))
                    .await?;
                let batch = data["jobs"]
                    .as_array()
                    .ok_or_else(|| GithubError::Parse("jobs missing".into()))?;
                for job in batch {
                    if job["status"] == "completed" {
                        continue;
                    }
                    let (Some(id), Some(required)) = (job["id"].as_u64(), job["labels"].as_array())
                    else {
                        complete = false;
                        continue;
                    };
                    if !seen.insert(id) {
                        continue;
                    }
                    let has = |label: &str| {
                        required
                            .iter()
                            .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(label)))
                    };
                    let counts = if required.iter().any(|v| {
                        v.as_str()
                            .is_some_and(|s| s.to_ascii_lowercase().starts_with("blacksmith-"))
                    }) {
                        Some(&mut hosted.blacksmith)
                    } else if !has("self-hosted")
                        && required
                            .iter()
                            .any(|v| v.as_str().is_some_and(crate::config::hosted_build_label))
                    {
                        Some(&mut hosted.github)
                    } else {
                        None
                    };
                    if let Some(counts) = counts {
                        if job["status"] == "in_progress" {
                            counts.running += 1;
                        } else {
                            counts.queued += 1;
                        }
                    }
                    if job["status"] != "queued" || labels.is_empty() {
                        continue;
                    }
                    // Opt in only to unqualified demand. A job requiring another
                    // label (e.g. GPU) must never provision a generic runner.
                    if accept_plain && required.len() == 1 && has("self-hosted") {
                        jobs.insert(id);
                        continue;
                    }
                    if required.iter().any(|v| {
                        v.as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(&labels[0]))
                    }) && required.iter().all(|v| {
                        v.as_str()
                            .is_some_and(|s| labels.iter().any(|l| l.eq_ignore_ascii_case(s)))
                    }) {
                        if let Some(id) = job["id"].as_u64() {
                            jobs.insert(id);
                        }
                    }
                }
                if batch.len() < 100 {
                    break;
                }
                if page == 3 && data["total_count"].as_u64().is_none_or(|n| n > 300) {
                    complete = false;
                }
            }
        }
        Ok(QueueSample {
            local: jobs.len(),
            hosted: complete.then_some(hosted),
        })
    }

    fn base(&self) -> String {
        let prefix = match self.endpoint.scope {
            Scope::Org => "orgs",
            Scope::Repo => "repos",
        };
        format!("https://api.github.com/{prefix}/{}", self.endpoint.target)
    }

    async fn get(&self, url: String) -> Result<serde_json::Value, GithubError> {
        let response = self
            .transport
            .send(HttpRequest {
                method: "GET".into(),
                url,
                body: None,
                bearer_override: None,
            })
            .await?;
        if response.status != 200 {
            return Err(GithubError::HttpStatus {
                status: response.status,
                body: response.body,
            });
        }
        serde_json::from_str(&response.body).map_err(|e| GithubError::Parse(e.to_string()))
    }

    pub async fn private_group(&self) -> Result<u64, GithubError> {
        self.private_target().await.map(|(group, _)| group)
    }

    /// Verify the owner at registration, even when a PAT targets a single repo.
    pub(crate) async fn private_target(&self) -> Result<(u64, bool), GithubError> {
        let base = self.base();
        match self.endpoint.scope {
            Scope::Repo => {
                let repo = self.get(base).await?;
                if repo["private"] == true && repo["visibility"] == "private" {
                    return Ok((1, repo["owner"]["type"] == "Organization"));
                }
            }
            Scope::Org => {
                let groups = self
                    .get(format!("{base}/actions/runner-groups?per_page=100"))
                    .await?;
                let mut default_id = None;
                for group in groups["runner_groups"].as_array().into_iter().flatten() {
                    if group["allows_public_repositories"] != false {
                        continue;
                    }
                    let Some(id) = group["id"].as_u64().filter(|id| *id > 0) else {
                        continue;
                    };
                    if group["visibility"] == "private"
                        && (group["default"] == true || group["name"] == "MiniRunner")
                    {
                        return Ok((id, true));
                    }
                    // GitHub Free reports its default group as "all" even when
                    // public repositories are excluded. Enterprise organizations
                    // can also have internal repositories, so verify the plan.
                    if group["default"] == true
                        && group["inherited"] == false
                        && group["visibility"] == "all"
                    {
                        default_id = Some(id);
                    }
                }
                if let Some(id) = default_id {
                    let org = self.get(base).await?;
                    if org_plan::verified_free(
                        &org,
                        &self.endpoint.target,
                        self.verify_free_plan_with_gh,
                    )
                    .await
                    {
                        return Ok((id, true));
                    }
                    return Err(GithubError::Auth(
                        "Could not verify the GitHub Free plan for this default runner group. Check the organization's plan access or configure a private MiniRunner group.".into(),
                    ));
                }
            }
        }
        Err(GithubError::Auth(
            "Expected a private repository or private-only MiniRunner/default runner group".into(),
        ))
    }

    pub async fn runner_busy(&self, id: u64, name: &str) -> Result<Option<bool>, GithubError> {
        let r = self
            .get(format!("{}/actions/runners/{id}", self.base()))
            .await?;
        if r["name"] != name || r["status"] != "online" {
            return Ok(None);
        }
        Ok(r["busy"].as_bool())
    }

    pub async fn unregister(&self, id: u64) -> Result<(), GithubError> {
        let response = self
            .transport
            .send(HttpRequest {
                method: "DELETE".into(),
                url: format!("{}/actions/runners/{id}", self.base()),
                body: None,
                bearer_override: None,
            })
            .await?;
        match response.status {
            204 | 404 => Ok(()),
            status => Err(GithubError::HttpStatus {
                status,
                body: response.body,
            }),
        }
    }
}

#[async_trait]
impl<T> GithubApi for GithubClient<T>
where
    T: HttpTransport + Sync,
{
    async fn generate_jitconfig(&self, request: &JitRequest) -> Result<JitConfig, GithubError> {
        let response = self
            .transport
            .send(HttpRequest {
                method: "POST".into(),
                url: jitconfig_url(self.endpoint.scope, &self.endpoint.target),
                body: Some(
                    serde_json::to_string(request)
                        .map_err(|err| GithubError::Parse(err.to_string()))?,
                ),
                bearer_override: None,
            })
            .await?;
        if response.status >= 300 {
            return Err(GithubError::HttpStatus {
                status: response.status,
                body: response.body,
            });
        }
        parse_jit_response(&response.body)
    }

    async fn upsert_variable(&self, name: &str, value: &str) -> Result<UpsertOutcome, GithubError> {
        upsert_variable(&self.transport, &self.endpoint, name, value).await
    }

    async fn billing_usage(&self, year: i32, month: u32) -> Result<BillingUsage, GithubError> {
        let url = if let Some(url) =
            billing_usage_url(self.endpoint.scope, &self.endpoint.target, year, month)
        {
            url
        } else {
            let repo = self.get(self.base()).await?;
            let owner = &repo["owner"];
            let login = owner["login"]
                .as_str()
                .filter(|login| {
                    crate::config::is_github_login(login)
                        && self
                            .endpoint
                            .target
                            .split_once('/')
                            .is_some_and(|(expected, _)| expected.eq_ignore_ascii_case(login))
                })
                .ok_or_else(|| GithubError::Parse("missing repository owner".into()))?;
            match owner["type"].as_str() {
                Some("Organization") => billing_usage_url(Scope::Org, login, year, month).unwrap(),
                Some("User") => format!("https://api.github.com/users/{login}/settings/billing/usage/summary?year={year}&month={month}"),
                _ => return Ok(BillingUsage::Unavailable { reason: "unknown billing owner".into() }),
            }
        };
        let response = match self
            .transport
            .send(HttpRequest {
                method: "GET".into(),
                url,
                body: None,
                bearer_override: None,
            })
            .await
        {
            Ok(response) => response,
            Err(err) => {
                return Ok(BillingUsage::Unavailable {
                    reason: err.to_string(),
                })
            }
        };
        if response.status >= 300 {
            return Ok(BillingUsage::Unavailable {
                reason: format!("billing endpoint returned HTTP {}", response.status),
            });
        }
        match parse_billing_usage(&response.body, self.included_minutes) {
            Ok(usage) => Ok(usage),
            Err(err) => Ok(BillingUsage::Unavailable {
                reason: err.to_string(),
            }),
        }
    }

    async fn list_recent_jobs(&self) -> Result<Vec<RemoteJob>, GithubError> {
        let Some(url) = recent_jobs_url(self.endpoint.scope, &self.endpoint.target) else {
            return Ok(Vec::new());
        };
        let runs = self.get(url).await?;
        let runs = runs["workflow_runs"]
            .as_array()
            .ok_or_else(|| GithubError::Parse("workflow_runs missing".into()))?;
        let mut jobs = Vec::new();
        for run in runs {
            let id = run["id"]
                .as_u64()
                .ok_or_else(|| GithubError::Parse("run id missing".into()))?;
            let result = self
                .get(format!(
                    "{}/actions/runs/{id}/jobs?per_page=100",
                    self.base()
                ))
                .await?;
            if !result["jobs"].is_array() {
                return Err(GithubError::Parse("jobs missing".into()));
            }
            jobs.extend(parse_workflow_jobs(&result.to_string())?);
        }
        Ok(jobs)
    }
}

pub struct ReqwestTransport {
    client: reqwest::Client,
    token: String,
}

impl ReqwestTransport {
    pub fn new(token: impl Into<String>) -> Result<Self, GithubError> {
        let token = token.into();
        if token.trim().is_empty() {
            return Err(GithubError::MissingCredentials);
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(12))
            .user_agent("MiniRunner/0.1")
            .build()
            .map_err(|err| GithubError::Transport(err.to_string()))?;
        Ok(Self { client, token })
    }
}

#[async_trait]
impl HttpTransport for ReqwestTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, GithubError> {
        let bearer = request
            .bearer_override
            .as_deref()
            .unwrap_or(self.token.as_str());
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|err| GithubError::Transport(err.to_string()))?;
        let mut builder = self
            .client
            .request(method, &request.url)
            .bearer_auth(bearer)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "MiniRunner/0.1");
        if let Some(body) = request.body {
            builder = builder
                .header("Content-Type", "application/json")
                .body(body);
        }
        let response = builder
            .send()
            .await
            .map_err(|err| GithubError::Transport(err.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| GithubError::Transport(err.to_string()))?;
        Ok(HttpResponse { status, body })
    }
}

/// Only legacy single-target setups have no reviewed repository list.
/// A rejected or invalid scoped request must never fall back to a broader grant.
fn installation_scope(config: &crate::Config) -> Result<Option<String>, GithubError> {
    use crate::app_setup::{Plan, MAX_TOKEN_REPOSITORIES};
    let g = &config.github;
    if g.app_organization.is_none() && g.repositories.is_empty() {
        return Ok(None);
    }
    if g.scope != Scope::Repo
        || g.repositories.first() != Some(&g.target)
        || g.repositories.len() > MAX_TOKEN_REPOSITORIES
        || !g.private_repos_only
    {
        return Err(GithubError::Auth(
            "Review your selected private repositories in MiniRunner.".into(),
        ));
    }
    let plan = Plan::from_config(config, g.app_organization.unwrap_or(g.app_billing));
    plan.validate().map_err(GithubError::Auth)?;
    let names: Vec<_> = plan
        .repositories
        .iter()
        .map(|repo| repo.split_once('/').expect("validated repository").1)
        .collect();
    Ok(Some(
        serde_json::json!({
            "repositories": names,
            "permissions": plan.permissions(),
        })
        .to_string(),
    ))
}

pub(crate) async fn exchange_installation_token<T: HttpTransport>(
    transport: &T,
    config: &crate::Config,
    jwt: &str,
) -> Result<(String, u64), GithubError> {
    let body = installation_scope(config)?;
    let response = transport
        .send(HttpRequest {
            method: "POST".into(),
            url: installation_token_url(&config.github.installation_id),
            body,
            bearer_override: Some(jwt.to_string()),
        })
        .await?;
    if response.status >= 300 {
        return Err(GithubError::HttpStatus {
            status: response.status,
            body: "Could not issue the installation token. Check GitHub App access and selected repositories.".into(),
        });
    }
    parse_installation_token(&response.body)
}

#[derive(Default)]
pub struct MockGithub {
    variables: Mutex<HashMap<String, String>>,
    pub jit_requests: Mutex<Vec<JitRequest>>,
    pub billing: Mutex<BillingUsage>,
    pub jobs: Mutex<Vec<RemoteJob>>,
    pub fail_upserts: Mutex<bool>,
}

impl MockGithub {
    pub fn variable(&self, name: &str) -> Option<String> {
        self.variables.lock().ok()?.get(name).cloned()
    }
}

#[async_trait]
impl GithubApi for MockGithub {
    async fn generate_jitconfig(&self, request: &JitRequest) -> Result<JitConfig, GithubError> {
        self.jit_requests
            .lock()
            .map_err(|_| GithubError::Transport("lock poisoned".into()))?
            .push(request.clone());
        Ok(JitConfig {
            encoded_jit_config: format!("jit-{}", request.name),
            runner_id: Some(1),
            runner_name: Some(request.name.clone()),
        })
    }

    async fn upsert_variable(&self, name: &str, value: &str) -> Result<UpsertOutcome, GithubError> {
        if *self
            .fail_upserts
            .lock()
            .map_err(|_| GithubError::Transport("lock poisoned".into()))?
        {
            return Err(GithubError::HttpStatus {
                status: 503,
                body: "unavailable".into(),
            });
        }
        let mut variables = self
            .variables
            .lock()
            .map_err(|_| GithubError::Transport("lock poisoned".into()))?;
        let outcome = if variables.contains_key(name) {
            UpsertOutcome::Updated
        } else {
            UpsertOutcome::Created
        };
        variables.insert(name.to_string(), value.to_string());
        Ok(outcome)
    }

    async fn billing_usage(&self, _year: i32, _month: u32) -> Result<BillingUsage, GithubError> {
        Ok(self
            .billing
            .lock()
            .map_err(|_| GithubError::Transport("lock poisoned".into()))?
            .clone())
    }

    async fn list_recent_jobs(&self) -> Result<Vec<RemoteJob>, GithubError> {
        Ok(self
            .jobs
            .lock()
            .map_err(|_| GithubError::Transport("lock poisoned".into()))?
            .clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Scripted {
        responses: Mutex<VecDeque<HttpResponse>>,
        calls: Mutex<Vec<HttpRequest>>,
    }

    #[async_trait]
    impl HttpTransport for Scripted {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, GithubError> {
            self.calls
                .lock()
                .map_err(|_| GithubError::Transport("lock".into()))?
                .push(request);
            self.responses
                .lock()
                .map_err(|_| GithubError::Transport("lock".into()))?
                .pop_front()
                .ok_or_else(|| GithubError::Transport("no scripted response".into()))
        }
    }

    fn reviewed_config() -> crate::Config {
        let mut c = crate::Config::default();
        c.github.app_organization = Some(true);
        c.github.installation_id = "31".into();
        c.github.scope = Scope::Repo;
        c.github.target = "Acme/web".into();
        c.github.repositories = vec!["Acme/web".into(), "acme/API".into()];
        c
    }

    #[tokio::test]
    async fn runtime_grant_is_limited_to_reviewed_names_and_features() {
        use serde_json::{json, Value};
        let mut c = reviewed_config();
        let api = scripted(Scope::Repo, &[r#"{"token":"scoped"}"#]);
        let (token, _) = exchange_installation_token(&api.transport, &c, "signed")
            .await
            .unwrap();
        assert_eq!(token, "scoped");
        let calls = api.transport.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "POST");
        assert_eq!(
            calls[0].url,
            "https://api.github.com/app/installations/31/access_tokens"
        );
        assert_eq!(calls[0].bearer_override.as_deref(), Some("signed"));
        let body: Value = serde_json::from_str(calls[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"repositories":["web","API"],"permissions":{
                "administration":"write","metadata":"read","actions":"read"
            }})
        );
        let permissions = |c: &crate::Config| {
            let body = installation_scope(c).unwrap().unwrap();
            let value: Value = serde_json::from_str(&body).unwrap();
            value["permissions"].clone()
        };
        c.router.github_auto = true;
        let mut auto = body["permissions"].clone();
        auto["variables"] = json!("write");
        assert_eq!(permissions(&c), auto);
        c.router.github_auto = false;
        c.router.free_pool = Some(crate::config::FreePool::for_owner(false));
        assert_eq!(permissions(&c), body["permissions"]);
        c.router.free_pool = Some(crate::config::FreePool::for_owner(true));
        let mut org = auto.clone();
        org["organization_administration"] = json!("read");
        assert_eq!(permissions(&c), org);
        c.router.free_pool = None;
        c.router.enabled = true;
        c.router.publish_state = true;
        c.github.app_billing = true;
        assert_eq!(permissions(&c), org);
    }

    #[tokio::test]
    async fn invalid_or_denied_scope_never_retries_with_a_full_token() {
        let legacy = crate::Config::default();
        assert!(installation_scope(&legacy).unwrap().is_none());
        let mut c = reviewed_config();
        let api = scripted(Scope::Repo, &[]);
        api.transport
            .responses
            .lock()
            .unwrap()
            .push_back(HttpResponse {
                status: 422,
                body: "server details".into(),
            });
        let err = exchange_installation_token(&api.transport, &c, "signed")
            .await
            .unwrap_err();
        assert!(!err.to_string().contains("server details"));
        for repositories in [
            vec![],
            vec!["Acme/web".into(), "other/private".into()],
            vec!["Acme/web".into(), "Acme/WEB".into()],
            vec!["acme/wrong".into()],
            vec!["Acme/web".into(), "acme/..".into()],
        ] {
            c.github.repositories = repositories;
            assert!(exchange_installation_token(&api.transport, &c, "signed")
                .await
                .is_err());
        }
        c.github.repositories = (0..500).map(|n| format!("Acme/r{n}")).collect();
        c.github.target = c.github.repositories[0].clone();
        assert!(installation_scope(&c).unwrap().is_some());
        c.github.repositories.push("Acme/overflow".into());
        assert!(exchange_installation_token(&api.transport, &c, "signed")
            .await
            .is_err());
        assert_eq!(api.transport.calls.lock().unwrap().len(), 1);
    }

    fn scripted(scope: Scope, responses: &[&str]) -> GithubClient<Scripted> {
        GithubClient::new(
            Scripted {
                calls: Mutex::new(Vec::new()),
                responses: Mutex::new(
                    responses
                        .iter()
                        .map(|body| HttpResponse {
                            status: 200,
                            body: body.to_string(),
                        })
                        .collect(),
                ),
            },
            GithubEndpoint::new(scope, "acme"),
            2000.,
        )
    }

    #[tokio::test]
    async fn pool_reads_org_limits_and_rejects_usage_for_a_different_owner() {
        let mut api = scripted(
            Scope::Repo,
            &[
                r#"{"budgets":[{"budget_scope":"organization","budget_type":"ProductPricing","budget_product_skus":["actions"],"budget_amount":0,"prevent_further_usage":true}]}"#,
                r#"{"owner":{"type":"Organization","login":"acme"}}"#,
                r#"{"usageItems":[{"product":"actions","grossAmount":5.7,"netAmount":0}]}"#,
                r#"{"owner":{"type":"Organization","login":"someone-else"}}"#,
            ],
        );
        api.target("acme/web");
        assert!(api.actions_zero_budget().await.unwrap());
        let usage = api.billing_usage(2026, 12).await.unwrap();
        assert_eq!(
            crate::free_pool::github_credit(&usage),
            crate::free_pool::Check::Ready
        );
        assert!(api.billing_usage(2026, 12).await.is_err());
        let calls = api.transport.calls.lock().unwrap();
        assert!(calls[0].url.ends_with(
            "/organizations/acme/settings/billing/budgets?scope=organization&per_page=100"
        ));
        assert!(calls[2]
            .url
            .ends_with("/organizations/acme/settings/billing/usage/summary?year=2026&month=12"));
        assert_eq!(calls.len(), 4);
        assert!(calls.iter().all(|request| request.method == "GET"));
    }

    #[tokio::test]
    async fn free_pool_writes_only_known_labels_and_preserves_foreign_variables() {
        use crate::free_pool::{BLACKSMITH, GITHUB, LOCAL};
        let private = r#"{"private":true,"visibility":"private","archived":false,"full_name":"acme/web","default_branch":"main"}"#;
        let mut api = scripted(
            Scope::Repo,
            &[
                r#"{"private":false}"#,
                private,
                r#"{"value":"another-team"}"#,
                private,
                r#"{"value":"self-hosted"}"#,
                private,
                r#"{"value":"self-hosted"}"#,
                "{}",
                private,
                "{}",
                "{}",
            ],
        );
        api.target("acme/web");
        api.transport.responses.lock().unwrap()[9].status = 404;
        assert!(api.publish_runner("third-party").await.is_err());
        assert!(api.publish_runner(GITHUB).await.is_err());
        assert!(api.publish_runner(BLACKSMITH).await.is_err());
        api.publish_runner(LOCAL).await.unwrap();
        api.publish_runner(GITHUB).await.unwrap();
        api.publish_runner(LOCAL).await.unwrap();
        let calls = api.transport.calls.lock().unwrap();
        let writes: Vec<_> = calls.iter().filter(|c| c.method != "GET").collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].method, "PATCH");
        assert!(writes[0]
            .url
            .ends_with("/repos/acme/web/actions/variables/MINIRUNNER"));
        assert_eq!(writes[1].method, "POST");
        for (write, label) in writes.iter().zip([GITHUB, LOCAL]) {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(write.body.as_ref().unwrap()).unwrap(),
                serde_json::json!({"name":"MINIRUNNER","value":label})
            );
        }
    }

    #[tokio::test]
    async fn standby_reclaims_before_waking_and_hands_off_after_reset() {
        use crate::free_pool::{MacSignal, MacState, GITHUB, LOCAL, MAC_VARIABLE, VARIABLE};
        let mut cfg = crate::Config::default();
        cfg.github.scope = Scope::Repo;
        cfg.github.target = "acme/web".into();
        cfg.github.repositories = vec![cfg.github.target.clone()];
        cfg.github.app_organization = Some(true);
        cfg.github.app_billing = true;
        cfg.github.app_id = "42".into();
        cfg.github.installation_id = "11".into();
        cfg.router.pool_standby = true;
        assert!(cfg.validate().is_err());
        cfg.router.free_pool = Some(crate::config::FreePool::for_owner(true));
        cfg.validate().unwrap();
        let private = r#"{"private":true,"visibility":"private","archived":false,"full_name":"acme/web","default_branch":"main"}"#;
        let old = MacSignal::new(&cfg, MacState::Online, 100).unwrap();
        let previous =
            serde_json::json!({"value":serde_json::to_string(&old).unwrap()}).to_string();
        let hosted = r#"{"value":"ubuntu-latest"}"#;
        for state in [MacState::Online, MacState::Paused, MacState::Offline] {
            let mac = MacSignal::new(&cfg, state, 133).unwrap();
            let order = if state == MacState::Offline {
                [(hosted, VARIABLE), (&*previous, MAC_VARIABLE)]
            } else {
                [(&*previous, MAC_VARIABLE), (hosted, VARIABLE)]
            };
            let mut api = scripted(Scope::Repo, &[private, order[0].0, "{}", order[1].0, "{}"]);
            api.target("acme/web");
            if state != MacState::Online {
                assert!(api.publish_pool(GITHUB, Some(&mac)).await.is_err());
            }
            api.publish_pool(LOCAL, Some(&mac)).await.unwrap();
            let calls = api.transport.calls.lock().unwrap();
            let names: Vec<_> = calls
                .iter()
                .filter(|c| c.method == "PATCH")
                .map(|c| c.url.rsplit('/').next().unwrap())
                .collect();
            assert_eq!(names, [order[0].1, order[1].1]);
        }
        let mut api = scripted(Scope::Repo, &[private, r#"{"value":"foreign"}"#]);
        api.target("acme/web");
        assert!(api.publish_pool(GITHUB, Some(&old)).await.is_err());
        assert!(api
            .transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|c| c.method == "GET"));
    }

    #[tokio::test]
    async fn auto_capacity_is_never_written_to_a_public_or_transferred_repository() {
        let mut api = scripted(
            Scope::Repo,
            &[
                r#"{"private":false,"visibility":"public","archived":false,"full_name":"acme/web","default_branch":"main"}"#,
                r#"{"private":true,"visibility":"private","archived":false,"full_name":"acme/moved","default_branch":"main"}"#,
                r#"{"private":true,"visibility":"private","archived":false,"full_name":"acme/web","default_branch":"main"}"#,
                "{}",
            ],
        );
        api.target("acme/web");
        assert!(api.publish_capacity("{}").await.is_err());
        assert!(api.publish_capacity("{}").await.is_err());
        assert!(api.publish_capacity("{}").await.is_ok());
        let requests = api.transport.calls.lock().unwrap();
        assert_eq!(
            requests
                .iter()
                .map(|r| r.method.as_str())
                .collect::<Vec<_>>(),
            ["GET", "GET", "GET", "PATCH"]
        );
        assert!(requests[3]
            .url
            .ends_with("/acme/web/actions/variables/MINIRUNNER_CAPACITY"));
    }

    #[tokio::test]
    async fn first_run_links_use_the_selected_private_repository_and_only_get() {
        let mut api = scripted(
            Scope::Repo,
            &[
                r#"{"private":true,"visibility":"private","archived":false,"full_name":"ACME/web","default_branch":"develop"}"#,
                r#"{"workflow_runs":[{"id":12,"status":"completed","conclusion":"success"}]}"#,
                r#"{"workflow_runs":[]}"#,
                r#"{"private":false,"visibility":"public","archived":false,"full_name":"acme/web","default_branch":"main"}"#,
                r#"{"private":true,"visibility":"private","archived":false,"full_name":"another/repo","default_branch":"main"}"#,
            ],
        );
        api.target("acme/web");
        assert_eq!(api.private_branch().await.unwrap(), "develop");
        assert_eq!(
            api.latest_check().await.unwrap(),
            Some(CheckRun {
                id: 12,
                status: "success".into()
            })
        );
        assert!(api.latest_check().await.unwrap().is_none());
        assert!(api.private_branch().await.is_err());
        assert!(api.private_branch().await.is_err());
        let requests = api.transport.calls.lock().unwrap();
        assert!(requests.iter().all(|r| r.method == "GET"));
        assert_eq!(requests[1].url,"https://api.github.com/repos/acme/web/actions/workflows/minirunner.yml/runs?per_page=1");
    }

    #[tokio::test]
    async fn free_default_group_requires_an_explicit_public_block_and_matching_owner() {
        let groups = r#"{"runner_groups":[{"id":7,"default":true,"inherited":false,"visibility":"all","allows_public_repositories":false}]}"#;
        let owner = r#"{"login":"Acme","plan":{"name":"free"}}"#;
        let api = scripted(Scope::Org, &[groups, owner]);
        assert_eq!(api.private_group().await.unwrap(), 7);
        assert_eq!(
            api.transport.calls.lock().unwrap()[1].url,
            "https://api.github.com/orgs/acme"
        );
        for plan in [
            r#"{"login":"acme","plan":{"name":"enterprise"}}"#,
            r#"{"login":"other","plan":{"name":"free"}}"#,
            r#"{"login":"acme"}"#,
            "{}",
        ] {
            assert!(scripted(Scope::Org, &[groups, plan])
                .private_group()
                .await
                .is_err());
        }
        for (from, to) in [
            (
                r#""allows_public_repositories":false"#,
                r#""allows_public_repositories":true"#,
            ),
            (r#""allows_public_repositories":false"#, r#""other":false"#),
            (r#""visibility":"all""#, r#""visibility":"selected""#),
            (r#""inherited":false"#, r#""inherited":true"#),
            (r#""default":true"#, r#""default":false"#),
            (r#""id":7"#, r#""id":0"#),
        ] {
            let modified = groups.replace(from, to);
            let api = scripted(Scope::Org, &[&modified, owner]);
            assert!(api.private_group().await.is_err());
            assert_eq!(api.transport.calls.lock().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn explicit_private_group_takes_priority_over_the_free_default() {
        let groups = r#"{"runner_groups":[{"id":1,"default":true,"inherited":false,"visibility":"all","allows_public_repositories":false},{"id":2,"name":"MiniRunner","visibility":"private","allows_public_repositories":false}]}"#;
        let api = scripted(Scope::Org, &[groups]);
        assert_eq!(api.private_group().await.unwrap(), 2);
        assert_eq!(api.transport.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn require_positive_private_evidence_and_online_identity() {
        for body in [
            r#"{"private":false,"visibility":"public"}"#,
            r#"{"private":true,"visibility":"internal"}"#,
            "{}",
        ] {
            assert!(scripted(Scope::Repo, &[body])
                .private_group()
                .await
                .is_err());
        }
        let api = scripted(
            Scope::Org,
            &[
                r#"{"runner_groups":[{"id":1,"default":true,"visibility":"all","allows_public_repositories":true},{"id":9,"name":"MiniRunner","visibility":"private","allows_public_repositories":false}]}"#,
                r#"{"name":"mr-1","status":"offline","busy":false}"#,
                r#"{"name":"mr-2","status":"online","busy":false}"#,
                r#"{"name":"mr-1","status":"online","busy":true}"#,
                r#"{"name":"mr-1","status":"online","busy":false}"#,
            ],
        );
        assert_eq!(api.private_group().await.unwrap(), 9);
        for expected in [None, None, Some(true), Some(false)] {
            assert_eq!(api.runner_busy(1, "mr-1").await.unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn fetch_jobs_for_each_workflow_run() {
        let api = scripted(
            Scope::Repo,
            &[
                r#"{"workflow_runs":[{"id":11},{"id":12}]}"#,
                r#"{"jobs":[{"id":7,"labels":["ubuntu-latest"]}]}"#,
                r#"{"jobs":[{"id":8,"labels":["minirunner-linux"]}]}"#,
            ],
        );
        let jobs = api.list_recent_jobs().await.unwrap();
        assert_eq!(jobs.len(), 2);
        let calls = api.transport.calls.lock().unwrap();
        assert!(calls[1].url.ends_with("/runs/11/jobs?per_page=100"));
        assert!(calls[2].url.ends_with("/runs/12/jobs?per_page=100"));
    }

    #[test]
    fn urls_follow_org_and_repo_shapes() {
        assert_eq!(
            jitconfig_url(Scope::Org, "acme"),
            "https://api.github.com/orgs/acme/actions/runners/generate-jitconfig"
        );
        assert_eq!(
            jitconfig_url(Scope::Repo, "acme/web"),
            "https://api.github.com/repos/acme/web/actions/runners/generate-jitconfig"
        );
        assert_eq!(
            variable_url(Scope::Org, "acme", "MINIRUNNER_STATE"),
            "https://api.github.com/orgs/acme/actions/variables/MINIRUNNER_STATE"
        );
        assert!(billing_usage_url(Scope::Org, "acme", 2026, 12)
            .unwrap()
            .contains("/organizations/acme/settings/billing/usage/summary?year=2026&month=12"));
        assert!(billing_usage_url(Scope::Repo, "acme/web", 2026, 12).is_none());
        assert!(recent_jobs_url(Scope::Org, "acme").is_none());
    }

    #[test]
    fn sandbox_charges_use_shared_credit_without_inflating_actions_minutes() {
        let usage = r#"{"usageItems":[
            {"product":"Actions","quantity":5,"grossAmount":0.03,"netAmount":0},
            {"product":"Cloud Sandbox","quantity":60,"grossAmount":8,"netAmount":0},
            {"product":"Compute","sku":"Sandbox memory","grossAmount":1,"netAmount":0},
            {"product":"Packages","grossAmount":2,"netAmount":0}
        ]}"#;
        let BillingUsage::Available {
            gross_amount,
            used_minutes,
            net_amount,
            ..
        } = parse_billing_usage(usage, 2000.).unwrap()
        else {
            panic!("missing usage")
        };
        assert_eq!(gross_amount, Some(9.03));
        assert_eq!(net_amount, Some(0.));
        assert_eq!(used_minutes, 5.);
        assert!(parse_billing_usage(r#"{"usageItems":[{"product":" "}]}"#, 2000.).is_err());
    }

    #[test]
    fn parses_billing_jit_and_jobs() {
        let usage = r#"{"usageItems":[
            {"product":"actions","sku":"Actions Linux","grossQuantity":400,"unitType":"minutes","netAmount":1.25},
            {"product":"packages","sku":"storage","quantity":2,"unitType":"gigabytes"}
        ]}"#;
        match parse_billing_usage(usage, 2_000.0).unwrap() {
            BillingUsage::Available {
                gross_amount,
                used_minutes,
                net_amount,
                percent,
                ..
            } => {
                assert_eq!(gross_amount, None);
                assert_eq!(used_minutes, 400.0);
                assert_eq!(net_amount, Some(1.25));
                assert!((percent - 20.0).abs() < 0.001);
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse_billing_usage(
            r#"{"total_minutes_used":1600,"included_minutes":2000}"#,
            2_000.0,
        )
        .unwrap()
        {
            BillingUsage::Available { percent, .. } => assert!((percent - 80.0).abs() < 0.001),
            other => panic!("unexpected {other:?}"),
        }

        let jit =
            parse_jit_response(r#"{"encoded_jit_config":"abc","runner":{"id":9,"name":"mini-1"}}"#)
                .unwrap();
        assert_eq!(jit.encoded_jit_config, "abc");
        assert_eq!(jit.runner_id, Some(9));

        let jobs = parse_workflow_jobs(
            r#"{"jobs":[{"id":4,"labels":["ubuntu-latest","self-hosted"],"started_at":"2024-01-01T00:00:00Z"}]}"#,
        )
        .unwrap();
        assert_eq!(jobs[0].label, "ubuntu-latest");
        assert_eq!(jobs[0].created_unix, 1_704_067_200);

        let (token, _) =
            parse_installation_token(r#"{"token":"ghs_abc","expires_at":"2024-01-01T01:00:00Z"}"#)
                .unwrap();
        assert_eq!(token, "ghs_abc");
        assert!(mint_app_jwt("123", "not a key", 1_700_000_000).is_err());
    }

    #[tokio::test]
    async fn upsert_patches_or_creates_and_billing_falls_back() {
        let scripted = Scripted {
            responses: Mutex::new(VecDeque::from([
                HttpResponse {
                    status: 404,
                    body: "missing".into(),
                },
                HttpResponse {
                    status: 201,
                    body: String::new(),
                },
            ])),
            calls: Mutex::new(Vec::new()),
        };
        let endpoint = GithubEndpoint::new(Scope::Org, "acme");
        let outcome = upsert_variable(
            &scripted,
            &endpoint,
            "MINIRUNNER_STATE",
            "{\"free_slots\":1}",
        )
        .await
        .unwrap();
        assert_eq!(outcome, UpsertOutcome::Created);
        {
            let calls = scripted.calls.lock().unwrap();
            assert_eq!(calls[0].method, "PATCH");
            assert!(calls[0]
                .url
                .ends_with("/actions/variables/MINIRUNNER_STATE"));
            assert_eq!(calls[1].method, "POST");
            assert!(calls[1].url.ends_with("/actions/variables"));
        }

        let repo = GithubClient::new(
            Scripted {
                responses: Mutex::new(VecDeque::from([
                    HttpResponse {status: 200, body: r#"{"owner":{"type":"User","login":"acme"}}"#.into()},
                    HttpResponse {status: 200, body: r#"{"usageItems":[{"product":"actions","grossAmount":11.2,"netAmount":0}]}"#.into()},
                ])),
                calls: Mutex::new(Vec::new()),
            },
            GithubEndpoint::new(Scope::Repo, "acme/web"),
            2_000.0,
        );
        match repo.billing_usage(2026, 12).await.unwrap() {
            BillingUsage::Available { gross_amount, .. } => assert_eq!(gross_amount, Some(11.2)),
            other => panic!("unexpected {other:?}"),
        }

        assert!(repo.transport.calls.lock().unwrap()[1]
            .url
            .ends_with("/users/acme/settings/billing/usage/summary?year=2026&month=12"));
        let org = GithubClient::new(
            Scripted {
                responses: Mutex::new(VecDeque::from([HttpResponse {
                    status: 403,
                    body: "forbidden".into(),
                }])),
                calls: Mutex::new(Vec::new()),
            },
            GithubEndpoint::new(Scope::Org, "acme"),
            2_000.0,
        );
        match org.billing_usage(2026, 12).await.unwrap() {
            BillingUsage::Unavailable { reason } => assert!(reason.contains("403")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn mock_records_variable_without_network() {
        let github = MockGithub::default();
        let first = github
            .upsert_variable("MINIRUNNER_STATE", "{\"free_slots\":2}")
            .await
            .unwrap();
        assert_eq!(first, UpsertOutcome::Created);
        let second = github
            .upsert_variable("MINIRUNNER_STATE", "{\"free_slots\":0}")
            .await
            .unwrap();
        assert_eq!(second, UpsertOutcome::Updated);
        assert!(github
            .variable("MINIRUNNER_STATE")
            .unwrap()
            .contains("\"free_slots\":0"));
    }
}
