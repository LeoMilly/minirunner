//! TOML configuration, validation, and the GitHub Actions `route` job snippet.
//! Secrets are rejected here; they belong in the macOS Keychain.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const EXAMPLE_TOML: &str = r#"
[github]
scope = "org" # "repo" | "org"
target = "your-org-or-repo"
auth_mode = "github_app" # "github_app" | "pat"

[runners]
os_mode = "linux" # "linux" | "macos" | "both"
linux_runtime = "colima" # "colima" | "docker" | "orbstack"
max_concurrent = 2
container_memory_gb = 6
min_idle = 1
max_idle = 2
node_max_old_space_mb = 4096

[scaling]
poll_interval_sec = 10
cpu_pause_percent = 80
mem_pressure_pause = "warn" # "warn" | "critical"
cooldown_samples = 3
pause_when_user_active = false

[cache]
root_dir = "~/Library/Application Support/MiniRunner/cache"
max_total_gb = 30
disk_free_watermark_gb = 25
disk_hard_floor_gb = 12
max_age_days = 14

[router]
state_variable = "MINIRUNNER_STATE"
push_on_change = true
heartbeat_interval_sec = 120
offline_timeout_sec = 300

[[providers]]
name = "This Mac"
kind = "local"
label = "minirunner-linux"

[[providers]]
name = "GitHub Free"
kind = "github_free"
label = "ubuntu-latest"
monthly_cap_percent = 80

[[providers]]
name = "Blacksmith"
kind = "label"
label = "blacksmith-4vcpu-ubuntu-2404"
"#;

const SECRET_KEYS: &[&str] = &[
    "token",
    "pat",
    "password",
    "private_key",
    "secret",
    "secrets",
    "client_secret",
    "github_token",
    "access_token",
    "app_private_key",
    "pem",
];

const HOSTED_LABELS: &[&str] = &[
    "ubuntu-latest",
    "ubuntu-22.04",
    "ubuntu-24.04",
    "ubuntu-20.04",
    "windows-latest",
    "windows-2022",
    "windows-2019",
    "macos-latest",
    "macos-15",
    "macos-14",
    "macos-13",
];

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config.toml: {0}")]
    Toml(String),
    #[error("refusing to read or write secrets in config.toml ({0}). Store the GitHub PAT or GitHub App private key in the macOS Keychain")]
    SecretsInFile(String),
    #[error("invalid config:\n{0}")]
    Invalid(String),
    #[error("config io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Repo,
    Org,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    GithubApp,
    Pat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsMode {
    Linux,
    Macos,
    Both,
}

impl OsMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Both => "both",
        }
    }

    pub fn uses_linux(self) -> bool {
        matches!(self, Self::Linux | Self::Both)
    }

    pub fn uses_macos(self) -> bool {
        matches!(self, Self::Macos | Self::Both)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinuxRuntime {
    Colima,
    Docker,
    Orbstack,
}

impl LinuxRuntime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Colima => "colima",
            Self::Docker => "docker",
            Self::Orbstack => "orbstack",
        }
    }

    /// Docker context MiniRunner should pass for this runtime.
    /// `None` leaves the current `docker` context unchanged.
    pub fn docker_context(self) -> Option<&'static str> {
        match self {
            Self::Colima => Some("colima"),
            Self::Docker => None,
            Self::Orbstack => Some("orbstack"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemPressurePause {
    Warn,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Local,
    GithubFree,
    Label,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::GithubFree => "github_free",
            Self::Label => "label",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GithubConfig {
    pub scope: Scope,
    pub target: String,
    pub auth_mode: AuthMode,
    /// Hard guardrail. MiniRunner will not boot when this is false.
    pub private_repos_only: bool,
    pub app_id: String,
    pub installation_id: String,
    /// Included Actions minutes used to turn the usage API into a percentage.
    pub included_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RunnersConfig {
    pub os_mode: OsMode,
    pub linux_runtime: LinuxRuntime,
    pub max_concurrent: u32,
    pub container_memory_gb: u32,
    pub min_idle: u32,
    pub max_idle: u32,
    pub node_max_old_space_mb: u32,
    pub container_platform: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ScalingConfig {
    pub poll_interval_sec: u64,
    pub cpu_pause_percent: u8,
    pub mem_pressure_pause: MemPressurePause,
    pub cooldown_samples: u32,
    pub pause_when_user_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CacheConfig {
    pub root_dir: String,
    pub max_total_gb: u64,
    pub disk_free_watermark_gb: u64,
    pub disk_hard_floor_gb: u64,
    pub max_age_days: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RouterConfig {
    pub state_variable: String,
    pub push_on_change: bool,
    pub heartbeat_interval_sec: u64,
    pub offline_timeout_sec: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Provider {
    pub name: String,
    pub kind: ProviderKind,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monthly_cap_percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub github: GithubConfig,
    pub runners: RunnersConfig,
    pub scaling: ScalingConfig,
    pub cache: CacheConfig,
    pub router: RouterConfig,
    pub providers: Vec<Provider>,
    /// Stays false until the first-run wizard finishes. Older files omit it.
    #[serde(default)]
    pub onboarding_completed: bool,
}

impl Default for GithubConfig {
    fn default() -> Self {
        Self {
            scope: Scope::Org,
            target: "your-org-or-repo".into(),
            auth_mode: AuthMode::GithubApp,
            private_repos_only: true,
            app_id: String::new(),
            installation_id: String::new(),
            included_minutes: 2_000,
        }
    }
}

impl Default for RunnersConfig {
    fn default() -> Self {
        Self {
            os_mode: OsMode::Linux,
            linux_runtime: LinuxRuntime::Colima,
            max_concurrent: 2,
            container_memory_gb: 6,
            min_idle: 1,
            max_idle: 2,
            node_max_old_space_mb: 4_096,
            container_platform: "linux/arm64".into(),
        }
    }
}

impl Default for ScalingConfig {
    fn default() -> Self {
        Self {
            poll_interval_sec: 10,
            cpu_pause_percent: 80,
            mem_pressure_pause: MemPressurePause::Warn,
            cooldown_samples: 3,
            pause_when_user_active: false,
        }
    }
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            root_dir: "~/Library/Application Support/MiniRunner/cache".into(),
            max_total_gb: 30,
            disk_free_watermark_gb: 25,
            disk_hard_floor_gb: 12,
            max_age_days: 14,
        }
    }
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            state_variable: "MINIRUNNER_STATE".into(),
            push_on_change: true,
            heartbeat_interval_sec: 120,
            offline_timeout_sec: 300,
        }
    }
}

impl Default for Provider {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: ProviderKind::Label,
            label: String::new(),
            monthly_cap_percent: None,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            github: GithubConfig::default(),
            runners: RunnersConfig::default(),
            scaling: ScalingConfig::default(),
            cache: CacheConfig::default(),
            router: RouterConfig::default(),
            onboarding_completed: false,
            providers: vec![
                Provider {
                    name: "This Mac".into(),
                    kind: ProviderKind::Local,
                    label: "minirunner-linux".into(),
                    monthly_cap_percent: None,
                },
                Provider {
                    name: "GitHub Free".into(),
                    kind: ProviderKind::GithubFree,
                    label: "ubuntu-latest".into(),
                    monthly_cap_percent: Some(80),
                },
                Provider {
                    name: "Blacksmith".into(),
                    kind: ProviderKind::Label,
                    label: "blacksmith-4vcpu-ubuntu-2404".into(),
                    monthly_cap_percent: None,
                },
            ],
        }
    }
}

/// Leave 1 GB of available memory unused so macOS is not pushed into swap.
pub const MEMORY_SAFETY_GB: f64 = 1.0;

/// Worker memory comes from RAM that is still available, not from installed RAM.
/// `held_by_workers_gb` is added back because those workers already reduced available memory.
pub fn linux_memory_cap_gb(available_gb: f64, held_by_workers_gb: f64) -> u32 {
    let usable = available_gb + held_by_workers_gb - MEMORY_SAFETY_GB;
    if usable < 1.0 {
        0
    } else {
        usable.floor() as u32
    }
}

pub fn memory_budget_error(
    config: &Config,
    available_gb: f64,
    held_by_workers_gb: f64,
) -> Option<String> {
    if !config.runners.os_mode.uses_linux() {
        return None;
    }
    let product = config
        .runners
        .container_memory_gb
        .saturating_mul(config.runners.max_concurrent);
    let cap = linux_memory_cap_gb(available_gb, held_by_workers_gb);
    if product > cap {
        Some(format!(
            "container_memory_gb * max_concurrent is {product} GB. Available memory leaves {cap} GB for workers after the OS and other apps."
        ))
    } else {
        None
    }
}

impl Config {
    pub fn parse(raw: &str) -> Result<Self, ConfigError> {
        if raw.contains("BEGIN PRIVATE KEY")
            || raw.contains("BEGIN RSA PRIVATE KEY")
            || raw.contains("github_pat_")
            || raw.contains("ghp_")
        {
            return Err(ConfigError::SecretsInFile(
                "embedded credential material".into(),
            ));
        }
        let value: toml::Value =
            toml::from_str(raw).map_err(|err| ConfigError::Toml(err.to_string()))?;
        let mut secrets = Vec::new();
        collect_secret_keys(&value, "", &mut secrets);
        if !secrets.is_empty() {
            return Err(ConfigError::SecretsInFile(secrets.join(", ")));
        }
        value
            .try_into()
            .map_err(|err: toml::de::Error| ConfigError::Toml(err.to_string()))
    }

    pub fn validation_errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if !self.github.private_repos_only {
            errors.push(
                "github.private_repos_only must stay true. MiniRunner will not manage runners that public repositories can schedule."
                    .into(),
            );
        }
        validate_target(self.github.scope, &self.github.target, &mut errors);
        if self.github.included_minutes == 0 {
            errors.push("github.included_minutes must be at least 1".into());
        }
        if self.github.app_id.chars().any(|ch| !(ch.is_ascii_digit()))
            && !self.github.app_id.is_empty()
        {
            errors.push("github.app_id must be a numeric GitHub App id".into());
        }
        if self
            .github
            .installation_id
            .chars()
            .any(|ch| !ch.is_ascii_digit())
            && !self.github.installation_id.is_empty()
        {
            errors.push("github.installation_id must be numeric".into());
        }

        let runners = &self.runners;
        if !(1..=8).contains(&runners.max_concurrent) {
            errors.push("runners.max_concurrent must be between 1 and 8".into());
        }
        if !(1..=12).contains(&runners.container_memory_gb) {
            errors.push("runners.container_memory_gb must be between 1 and 12".into());
        }
        if runners.min_idle == 0 {
            errors.push(
                "runners.min_idle must be at least 1 so GitHub has a warm runner to route to"
                    .into(),
            );
        }
        if runners.min_idle > runners.max_idle {
            errors.push("runners.min_idle cannot exceed runners.max_idle".into());
        }
        if runners.max_idle > runners.max_concurrent {
            errors.push("runners.max_idle cannot exceed runners.max_concurrent".into());
        }
        let heap_limit = runners.container_memory_gb.saturating_mul(1024);
        if runners.node_max_old_space_mb < 512 || runners.node_max_old_space_mb > heap_limit {
            errors.push(format!(
                "runners.node_max_old_space_mb ({}) must be between 512 and the container budget ({} MB)",
                runners.node_max_old_space_mb, heap_limit
            ));
        }
        if !matches!(
            runners.container_platform.as_str(),
            "linux/arm64" | "linux/amd64"
        ) {
            errors.push("runners.container_platform must be linux/arm64 or linux/amd64".into());
        }
        if runners.os_mode.uses_linux() {
            let product = runners
                .container_memory_gb
                .saturating_mul(runners.max_concurrent);
            if product == 0 {
                errors.push("container_memory_gb * max_concurrent must be at least 1 GB".into());
            }
        }

        let scaling = &self.scaling;
        if !(1..=3_600).contains(&scaling.poll_interval_sec) {
            errors.push("scaling.poll_interval_sec must be between 1 and 3600".into());
        }
        if !(1..=100).contains(&scaling.cpu_pause_percent) {
            errors.push("scaling.cpu_pause_percent must be between 1 and 100".into());
        }
        if !(1..=30).contains(&scaling.cooldown_samples) {
            errors.push("scaling.cooldown_samples must be between 1 and 30".into());
        }

        let cache = &self.cache;
        if cache.root_dir.trim().is_empty() {
            errors.push("cache.root_dir is required".into());
        }
        if !(1..=200).contains(&cache.max_total_gb) {
            errors.push("cache.max_total_gb must be between 1 and 200".into());
        }
        if cache.disk_hard_floor_gb == 0 || cache.disk_free_watermark_gb == 0 {
            errors.push("cache disk thresholds must be greater than 0".into());
        }
        if cache.disk_hard_floor_gb >= cache.disk_free_watermark_gb {
            errors.push(
                "cache.disk_hard_floor_gb must be lower than cache.disk_free_watermark_gb".into(),
            );
        }
        if !(1..=365).contains(&cache.max_age_days) {
            errors.push("cache.max_age_days must be between 1 and 365".into());
        }

        let router = &self.router;
        if !valid_variable_name(&router.state_variable) {
            errors.push(
                "router.state_variable must be a GitHub Actions variable name (letters, digits, underscore)"
                    .into(),
            );
        }
        if !(10..=3_600).contains(&router.heartbeat_interval_sec) {
            errors.push("router.heartbeat_interval_sec must be between 10 and 3600".into());
        }
        if !(30..=3_600).contains(&router.offline_timeout_sec) {
            errors.push("router.offline_timeout_sec must be between 30 and 3600".into());
        }

        if self.providers.is_empty() {
            errors.push("at least one [[providers]] entry is required".into());
        }
        let local_count = self
            .providers
            .iter()
            .filter(|provider| provider.kind == ProviderKind::Local)
            .count();
        if local_count != 1 {
            errors.push("exactly one provider with kind = \"local\" is required".into());
        }
        let overflow_count = self
            .providers
            .iter()
            .filter(|provider| provider.kind != ProviderKind::Local)
            .count();
        if overflow_count == 0 {
            errors.push(
                "add a github_free or label provider so overflow routing has a runs-on label"
                    .into(),
            );
        }
        let mut names = Vec::new();
        let mut labels = Vec::new();
        for provider in &self.providers {
            if provider.name.trim().is_empty() {
                errors.push("provider name is required".into());
            }
            if !valid_label(&provider.label) {
                errors.push(format!(
                    "provider '{}' label '{}' must be a single runs-on token",
                    provider.name, provider.label
                ));
            }
            if provider.kind == ProviderKind::Local
                && HOSTED_LABELS
                    .iter()
                    .any(|hosted| hosted.eq_ignore_ascii_case(&provider.label))
            {
                errors.push(format!(
                    "local provider label '{}' is a GitHub-hosted runner label. Use a private self-hosted label.",
                    provider.label
                ));
            }
            if let Some(cap) = provider.monthly_cap_percent {
                if !(1..=100).contains(&cap) {
                    errors.push(format!(
                        "provider '{}' monthly_cap_percent must be between 1 and 100",
                        provider.name
                    ));
                }
            }
            if names.iter().any(|name: &String| name == &provider.name) {
                errors.push(format!("duplicate provider name '{}'", provider.name));
            }
            if labels.iter().any(|label: &String| label == &provider.label) {
                errors.push(format!("duplicate provider label '{}'", provider.label));
            }
            names.push(provider.name.clone());
            labels.push(provider.label.clone());
        }
        errors
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let errors = self.validation_errors();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(errors.join("\n")))
        }
    }

    pub fn to_toml(&self) -> Result<String, ConfigError> {
        let text =
            toml::to_string_pretty(self).map_err(|err| ConfigError::Toml(err.to_string()))?;
        let mut secrets = Vec::new();
        if let Ok(value) = toml::from_str::<toml::Value>(&text) {
            collect_secret_keys(&value, "", &mut secrets);
        }
        if !secrets.is_empty() || text.contains("ghp_") || text.contains("BEGIN PRIVATE KEY") {
            return Err(ConfigError::SecretsInFile(secrets.join(", ")));
        }
        Ok(text)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let text = self.to_toml()?;
        fs::write(path, text)?;
        Ok(())
    }

    pub fn load_path(path: &Path) -> Result<Self, ConfigError> {
        let raw = fs::read_to_string(path)?;
        let config = Self::parse(&raw)?;
        config.validate()?;
        Ok(config)
    }

    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            let config = Config::default();
            config.save_to_path(path)?;
            return Ok(config);
        }
        Self::load_path(path)
    }

    pub fn cache_root(&self) -> PathBuf {
        expand_tilde(&self.cache.root_dir)
    }

    pub fn local_label(&self) -> String {
        local_label(&self.providers)
    }

    pub fn default_overflow_label(&self) -> String {
        default_overflow_label(&self.providers)
    }

    pub fn route_yaml(&self) -> String {
        route_yaml(self)
    }
}

pub fn local_label(providers: &[Provider]) -> String {
    providers
        .iter()
        .find(|provider| provider.kind == ProviderKind::Local)
        .map(|provider| provider.label.clone())
        .unwrap_or_else(|| "minirunner-linux".into())
}

pub fn default_overflow_label(providers: &[Provider]) -> String {
    providers
        .iter()
        .find(|provider| provider.kind != ProviderKind::Local)
        .map(|provider| provider.label.clone())
        .unwrap_or_else(|| "ubuntu-latest".into())
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(path));
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

pub fn default_config_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/minirunner/config.toml")
}

pub fn default_work_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/MiniRunner/work")
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local/share/minirunner/work")
    }
}

fn collect_secret_keys(value: &toml::Value, path: &str, found: &mut Vec<String>) {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if SECRET_KEYS.contains(&key.to_ascii_lowercase().as_str()) {
                    found.push(child_path.clone());
                }
                collect_secret_keys(child, &child_path, found);
            }
        }
        toml::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                collect_secret_keys(child, &format!("{path}[{index}]"), found);
            }
        }
        _ => {}
    }
}

pub fn parse_scope(value: &str) -> Result<Scope, ConfigError> {
    match value.trim() {
        "repo" => Ok(Scope::Repo),
        "org" => Ok(Scope::Org),
        _ => Err(ConfigError::Invalid(
            "github.scope must be \"repo\" or \"org\"".into(),
        )),
    }
}

pub fn github_target_error(scope: Scope, target: &str) -> Option<String> {
    let mut errors = Vec::new();
    validate_target(scope, target, &mut errors);
    if errors.is_empty() {
        None
    } else {
        Some(errors.join("\n"))
    }
}

fn validate_target(scope: Scope, target: &str, errors: &mut Vec<String>) {
    let target = target.trim();
    if target.is_empty() {
        errors.push("github.target is required".into());
        return;
    }
    if target.contains("..") || target.contains('\\') || target.contains(' ') {
        errors.push("github.target contains invalid characters".into());
    }
    match scope {
        Scope::Org => {
            if target.contains('/') {
                errors.push(
                    "github.scope is org, so target must be an organization login without a slash"
                        .into(),
                );
            } else if !is_github_login(target) {
                errors.push("github.target is not a valid GitHub organization login".into());
            }
        }
        Scope::Repo => {
            let mut parts = target.split('/');
            let owner = parts.next();
            let repo = parts.next();
            let extra = parts.next();
            match (owner, repo, extra) {
                (Some(owner), Some(repo), None)
                    if is_github_login(owner) && is_github_repo_name(repo) => {}
                _ => errors.push(
                    "github.scope is repo, so target must be owner/repo. MiniRunner only serves private repositories."
                        .into(),
                ),
            }
        }
    }
}

fn is_github_login(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 39
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        && !value.ends_with('-')
}

fn is_github_repo_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 100
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.'))
}

fn valid_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn valid_label(label: &str) -> bool {
    let mut chars = label.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    !label.is_empty()
        && label.len() <= 80
        && label
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

pub fn route_yaml(config: &Config) -> String {
    let mut yaml = String::from(
        "# MiniRunner route job. Paste this into a private repository workflow.\n# Jobs that should follow the router need `needs: route` and `runs-on: ${{ needs.route.outputs.runner }}`.\n# Provider priority:\n",
    );
    for (index, provider) in config.providers.iter().enumerate() {
        let cap = provider
            .monthly_cap_percent
            .map(|value| format!(" monthly cap {value}%"))
            .unwrap_or_default();
        yaml.push_str(&format!(
            "# {}. {} [{}] runs-on: {}{cap}\n",
            index + 1,
            provider.name,
            provider.kind.as_str(),
            provider.label
        ));
    }
    let body = ROUTE_TEMPLATE
        .replace(
            "__TIMEOUT__",
            &config.router.offline_timeout_sec.to_string(),
        )
        .replace("__MAC__", &local_label(&config.providers))
        .replace("__FALLBACK__", &default_overflow_label(&config.providers))
        .replace("__VAR__", &config.router.state_variable);
    yaml.push_str(&body);
    yaml
}

const ROUTE_TEMPLATE: &str = r#"jobs:
  route:
    name: route
    runs-on: ubuntu-latest
    outputs:
      runner: ${{ steps.pick.outputs.runner }}
    steps:
      - name: Private repositories only
        run: |
          if [ "${{ github.event.repository.private }}" != "true" ]; then
            echo "MiniRunner refuses public repositories."
            exit 1
          fi
      - name: Pick runner from __VAR__
        id: pick
        env:
          MINIRUNNER_STATE: ${{ vars.__VAR__ }}
          OFFLINE_TIMEOUT_SEC: "__TIMEOUT__"
          MAC_LABEL: "__MAC__"
          FALLBACK_LABEL: "__FALLBACK__"
        run: |
          python3 - <<'PY'
          import json, os, time
          raw = os.environ.get("MINIRUNNER_STATE", "").strip()
          timeout = int(os.environ.get("OFFLINE_TIMEOUT_SEC", "300"))
          mac_default = os.environ.get("MAC_LABEL", "")
          fallback = os.environ.get("FALLBACK_LABEL", "ubuntu-latest")
          runner = fallback
          try:
              state = json.loads(raw) if raw else {}
              updated = int(state.get("updated_at") or 0)
              age = time.time() - updated
              free_slots = int(state.get("free_slots") or 0)
              mac = state.get("mac_label") or mac_default
              overflow = state.get("overflow_label") or fallback
              if raw and age <= timeout and free_slots > 0:
                  runner = mac
              elif raw and isinstance(state, dict) and "overflow_label" in state:
                  runner = overflow
              else:
                  runner = fallback
          except Exception:
              runner = fallback
          with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as handle:
              handle.write(f"runner={runner}\n")
          PY
  build:
    name: build
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: echo "MiniRunner routed this job to $RUNNER_NAME"
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_example_matches_defaults_and_round_trips() {
        let parsed = Config::parse(EXAMPLE_TOML).unwrap();
        assert_eq!(parsed, Config::default());
        parsed.validate().unwrap();
        let text = parsed.to_toml().unwrap();
        let again = Config::parse(&text).unwrap();
        assert_eq!(parsed, again);
        assert!(text.contains("private_repos_only = true"));
        assert!(!text.contains("ghp_"));
        assert!(!text.to_ascii_lowercase().contains("private_key"));
    }

    #[test]
    fn missing_file_gets_documented_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let loaded = Config::load_or_default(&path).unwrap();
        assert_eq!(loaded, Config::default());
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("MINIRUNNER_STATE"));
        assert!(!raw.contains("BEGIN PRIVATE KEY"));
    }

    #[test]
    fn rejects_secrets_and_public_repos() {
        let mut raw = EXAMPLE_TOML.to_string();
        raw.push_str("\n[github.credentials]\ntoken = \"ghp_abcdefghijklmnopqrstuvwxyz\"\n");
        let err = Config::parse(&raw).unwrap_err();
        assert!(err.to_string().contains("Keychain"), "{err}");

        let pem = format!("{EXAMPLE_TOML}\n# -----BEGIN PRIVATE KEY-----\n");
        assert!(Config::parse(&pem).is_err());

        let mut config = Config::default();
        config.github.private_repos_only = false;
        let err = config.validate().unwrap_err().to_string();
        assert!(err.contains("private_repos_only"));

        config = Config::default();
        config.github.scope = Scope::Repo;
        config.github.target = "only-owner".into();
        assert!(config.validate().is_err());

        config.github.target = "acme/private-web".into();
        assert!(config.validate().is_ok());

        config.github.scope = Scope::Org;
        config.github.target = "acme/private-web".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_hosted_local_labels_and_unsafe_memory() {
        let mut config = Config::default();
        config.providers[0].label = "ubuntu-latest".into();
        assert!(config
            .validate()
            .unwrap_err()
            .to_string()
            .contains("GitHub-hosted"));

        config = Config::default();
        config.runners.max_concurrent = 3;
        config.runners.container_memory_gb = 6;
        assert!(config.validate().is_ok());
        assert!(memory_budget_error(&config, 5.0, 0.0)
            .unwrap()
            .contains("4 GB"));
        assert!(memory_budget_error(&config, 5.0, 14.0).is_none());
        assert!(memory_budget_error(&config, 20.0, 0.0).is_none());

        config = Config::default();
        config.runners.node_max_old_space_mb = 9_000;
        assert!(config.validate().is_err());

        config = Config::default();
        config.cache.disk_hard_floor_gb = 30;
        assert!(config.validate().is_err());

        config = Config::default();
        config.runners.min_idle = 3;
        assert!(config.validate().is_err());
    }

    #[test]
    fn route_yaml_uses_current_labels_variable_and_timeout() {
        let yaml = Config::default().route_yaml();
        assert!(yaml.contains("vars.MINIRUNNER_STATE"));
        assert!(yaml.contains("OFFLINE_TIMEOUT_SEC: \"300\""));
        assert!(yaml.contains("minirunner-linux"));
        assert!(yaml.contains("ubuntu-latest"));
        assert!(yaml.contains("blacksmith-4vcpu-ubuntu-2404"));
        assert!(yaml.contains("github.event.repository.private"));
        assert!(yaml.contains("name: route"));
        assert!(yaml.contains("free_slots"));
        assert!(yaml.contains("overflow_label"));

        let mut config = Config::default();
        config.router.state_variable = "CUSTOM_STATE".into();
        config.router.offline_timeout_sec = 180;
        config.providers[0].label = "minirunner-macos".into();
        config.providers[1].label = "ubuntu-24.04".into();
        let yaml = config.route_yaml();
        assert!(yaml.contains("vars.CUSTOM_STATE"));
        assert!(yaml.contains("OFFLINE_TIMEOUT_SEC: \"180\""));
        assert!(yaml.contains("minirunner-macos"));
        assert!(yaml.contains("ubuntu-24.04"));
    }

    #[test]
    fn onboarding_flag_is_false_until_the_wizard_finishes_and_old_files_load() {
        let parsed = Config::parse(EXAMPLE_TOML).unwrap();
        assert!(!EXAMPLE_TOML.contains("onboarding_completed"));
        assert!(!parsed.onboarding_completed);
        assert_eq!(parsed, Config::default());

        let mut finished = Config::default();
        finished.onboarding_completed = true;
        let text = finished.to_toml().unwrap();
        assert!(text.contains("onboarding_completed = true"));
        let again = Config::parse(&text).unwrap();
        assert!(again.onboarding_completed);
        again.validate().unwrap();
    }

    #[test]
    fn tilde_expansion_uses_home() {
        let expanded = expand_tilde("~/Library/Application Support/MiniRunner/cache");
        assert!(
            expanded.is_absolute() || expanded.starts_with(dirs::home_dir().unwrap_or_default())
        );
        assert!(expanded.ends_with("Library/Application Support/MiniRunner/cache"));
    }
}
