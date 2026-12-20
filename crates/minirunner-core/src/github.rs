//! Outbound GitHub client. Routing tests use [`MockGithub`] or a scripted transport
//! so no credentials or network are required.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::Scope;
use crate::timeutil::{now_unix, parse_iso8601_unix};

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
}

impl<T> GithubClient<T> {
    pub fn new(transport: T, endpoint: GithubEndpoint, included_minutes: f64) -> Self {
        Self {
            transport,
            endpoint,
            included_minutes,
        }
    }
}

impl<T: HttpTransport> GithubClient<T> {
    pub(crate) fn target(&mut self, name: &str) {
        self.endpoint.target = name.to_owned();
    }

    pub async fn queued_jobs(&self, labels: &[String]) -> Result<usize, GithubError> {
        self.queue_sample(labels).await.map(|sample| sample.local)
    }

    pub async fn queue_sample(&self, labels: &[String]) -> Result<QueueSample, GithubError> {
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
                        && required.iter().any(|v| {
                            v.as_str().is_some_and(|s| {
                                crate::config::HOSTED_LABELS
                                    .iter()
                                    .any(|label| s.eq_ignore_ascii_case(label))
                            })
                        })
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
                if let Some(id) = groups["runner_groups"]
                    .as_array()
                    .and_then(|list| {
                        list.iter().find(|g| {
                            g["allows_public_repositories"] == false
                                && g["visibility"] == "private"
                                && (g["default"] == true || g["name"] == "MiniRunner")
                        })
                    })
                    .and_then(|g| g["id"].as_u64())
                {
                    return Ok((id, true));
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

pub async fn exchange_installation_token<T: HttpTransport>(
    transport: &T,
    installation_id: &str,
    jwt: &str,
) -> Result<(String, u64), GithubError> {
    let response = transport
        .send(HttpRequest {
            method: "POST".into(),
            url: installation_token_url(installation_id),
            body: None,
            bearer_override: Some(jwt.to_string()),
        })
        .await?;
    if response.status >= 300 {
        return Err(GithubError::HttpStatus {
            status: response.status,
            body: response.body,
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
