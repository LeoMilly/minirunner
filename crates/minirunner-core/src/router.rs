//! Publish availability and fall back to GitHub Actions.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{local_label, Provider, ProviderKind};
use crate::github::{BillingUsage, GithubApi, GithubError};

/// Deliberately separate from the budgeted Hybrid router's state. This signal
/// contains no credentials, repository names, billing data or hosted labels.
pub const AUTO_VARIABLE: &str = "MINIRUNNER_CAPACITY";

/// Remaining room before recent reservations. None means budget-only routing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capacity {
    /// Time of the oldest queue scan, independent of heartbeat publication.
    #[serde(default)]
    pub sampled_at: Option<u64>,
    pub github: Option<u32>,
    pub blacksmith: Option<u32>,
    pub retry_seconds: u32,
    pub blacksmith_offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterPayload {
    #[serde(default)]
    pub capacity: Capacity,
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub offline_timeout_sec: u64,
    #[serde(default)]
    pub org_variable: bool,
    #[serde(default)]
    pub blacksmith_budget_usd: u32,
    #[serde(default)]
    pub github_enabled: bool,
    #[serde(default)]
    pub billing_at: u64,
    #[serde(default)]
    pub github_jobs: u32,
    pub free_slots: u32,
    pub mac_label: String,
    pub overflow_label: String,
    pub updated_at: u64,
}

impl RouterPayload {
    pub fn availability_json(&self) -> String {
        serde_json::json!({
            "version": 1,
            "mac_label": self.mac_label,
            "updated_at": self.updated_at,
            "free_slots": if self.offline {0} else {self.free_slots},
            "offline": self.offline,
        })
        .to_string()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn materially_eq(&self, other: &Self) -> bool {
        // A fresh scan with unchanged counts can wait for the next heartbeat.
        let capacity = Capacity {
            sampled_at: other.capacity.sampled_at,
            ..self.capacity
        };
        capacity == other.capacity
            && self.offline == other.offline
            && self.offline_timeout_sec == other.offline_timeout_sec
            && self.org_variable == other.org_variable
            && self.blacksmith_budget_usd == other.blacksmith_budget_usd
            && self.github_enabled == other.github_enabled
            && self.billing_at == other.billing_at
            && self.github_jobs == other.github_jobs
            && self.free_slots == other.free_slots
            && self.mac_label == other.mac_label
            && self.overflow_label == other.overflow_label
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverflowSelection {
    pub label: String,
    pub provider_name: String,
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PublishReason {
    Initial,
    Change,
    Heartbeat,
    Offline,
    Manual,
}

impl PublishReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Initial => "initial",
            Self::Change => "change",
            Self::Heartbeat => "heartbeat",
            Self::Offline => "offline",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteTarget {
    Mac,
    Overflow,
    Fallback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub at_unix: u64,
    pub reason: String,
    pub ok: bool,
    pub detail: String,
    pub free_slots: u32,
    pub overflow_label: String,
    pub payload_json: String,
}

#[derive(Debug, Error)]
pub enum RouterError {
    #[error(transparent)]
    Github(#[from] GithubError),
}

#[derive(Debug, Clone)]
pub struct PublishPlanner {
    confirm_free_slots: bool,
    last_published: Option<RouterPayload>,
    last_success_unix: Option<u64>,
    heartbeat_interval_sec: u64,
    push_on_change: bool,
}

impl PublishPlanner {
    pub fn for_router(config: &crate::config::RouterConfig) -> Self {
        if config.free_pool.is_some() {
            // Refresh even unchanged labels so an externally reset variable recovers.
            return Self::new(if config.pool_standby { 30 } else { 60 }, true);
        }
        if config.github_auto {
            // The Actions job accepts a sample for 90 s. Publish changes on
            // the next scan, with room for two missed idle heartbeats.
            return Self::new(30, true);
        }
        let mut planner = Self::new(config.heartbeat_interval_sec, config.push_on_change);
        planner.confirm_free_slots = config.publish_state;
        planner
    }

    pub fn new(heartbeat_interval_sec: u64, push_on_change: bool) -> Self {
        Self {
            confirm_free_slots: false,
            last_published: None,
            last_success_unix: None,
            heartbeat_interval_sec,
            push_on_change,
        }
    }

    pub fn plan(
        &self,
        desired: &RouterPayload,
        now: u64,
        manual: bool,
        offline: bool,
    ) -> Option<PublishReason> {
        if offline {
            return Some(PublishReason::Offline);
        }
        if manual {
            return Some(PublishReason::Manual);
        }
        let Some(previous) = &self.last_published else {
            return Some(PublishReason::Initial);
        };
        let changed = !previous.materially_eq(desired);
        if changed && self.push_on_change {
            return Some(PublishReason::Change);
        }
        if let Some(last) = self.last_success_unix {
            // A slim probe waits 24s for evidence of life before using a free slot.
            let interval = if self.confirm_free_slots && desired.free_slots > 0 {
                10
            } else if desired.capacity.github.is_some() || desired.capacity.blacksmith.is_some() {
                // The client will not use a capped provider's sample after 60 s.
                self.heartbeat_interval_sec.min(30)
            } else {
                self.heartbeat_interval_sec
            };
            if now.saturating_sub(last) >= interval {
                return Some(if changed {
                    PublishReason::Change
                } else {
                    PublishReason::Heartbeat
                });
            }
        }
        None
    }

    pub fn mark_published(&mut self, payload: RouterPayload, now: u64) {
        self.last_published = Some(payload);
        self.last_success_unix = Some(now);
    }
}

pub fn select_overflow(providers: &[Provider], _billing: &BillingUsage) -> OverflowSelection {
    if let Some(p) = providers
        .iter()
        .find(|p| p.kind == ProviderKind::GithubFree)
    {
        return OverflowSelection {
            label: p.label.clone(),
            provider_name: p.name.clone(),
            kind: p.kind.as_str().into(),
        };
    }
    OverflowSelection {
        label: "ubuntu-latest".into(),
        provider_name: "GitHub Actions".into(),
        kind: "github_free".into(),
    }
}

pub fn decide_route(raw_json: Option<&str>, now: u64, offline_timeout_sec: u64) -> RouteTarget {
    let Some(raw) = raw_json.map(str::trim).filter(|value| !value.is_empty()) else {
        return RouteTarget::Fallback;
    };
    let Ok(state) = serde_json::from_str::<RouterPayload>(raw) else {
        return RouteTarget::Fallback;
    };
    if state.offline
        || state.updated_at > now
        || now.saturating_sub(state.updated_at) > offline_timeout_sec
    {
        return RouteTarget::Fallback;
    }
    if state.free_slots > 0 {
        RouteTarget::Mac
    } else if state.github_enabled
        && state.capacity.github.is_none_or(|slots| {
            slots > 0
                && state
                    .capacity
                    .sampled_at
                    .is_some_and(|at| at > 0 && at <= state.updated_at && now - at <= 60)
        })
        && state.github_jobs > 0
        && state.billing_at <= now
        && now - state.billing_at <= 300
        && crate::timeutil::year_month(now) == crate::timeutil::year_month(state.billing_at)
    {
        RouteTarget::Overflow
    } else {
        RouteTarget::Fallback
    }
}

pub struct StatePublisher<G> {
    github: G,
    variable: String,
    history: Vec<SyncRecord>,
}

impl<G: GithubApi> StatePublisher<G> {
    pub fn new(github: G, variable: impl Into<String>) -> Self {
        Self {
            github,
            variable: variable.into(),
            history: Vec::new(),
        }
    }

    pub fn github(&self) -> &G {
        &self.github
    }

    pub fn history(&self) -> &[SyncRecord] {
        &self.history
    }

    pub async fn push(
        &mut self,
        payload: &RouterPayload,
        reason: PublishReason,
        now: u64,
    ) -> Result<SyncRecord, RouterError> {
        let json = payload.to_json();
        let result = self.github.upsert_variable(&self.variable, &json).await;
        let record = match &result {
            Ok(outcome) => SyncRecord {
                at_unix: now,
                reason: reason.as_str().into(),
                ok: true,
                detail: outcome.as_str().into(),
                free_slots: payload.free_slots,
                overflow_label: payload.overflow_label.clone(),
                payload_json: json,
            },
            Err(err) => SyncRecord {
                at_unix: now,
                reason: reason.as_str().into(),
                ok: false,
                detail: err.to_string(),
                free_slots: payload.free_slots,
                overflow_label: payload.overflow_label.clone(),
                payload_json: json,
            },
        };
        self.history.push(record.clone());
        if self.history.len() > 50 {
            let extra = self.history.len() - 50;
            self.history.drain(0..extra);
        }
        result?;
        Ok(record)
    }

    pub async fn push_offline(
        &mut self,
        mac_label: &str,
        overflow_label: &str,
        now: u64,
    ) -> Result<SyncRecord, RouterError> {
        let payload = RouterPayload {
            capacity: Capacity::default(),
            billing_at: 0,
            offline: true,
            org_variable: false,
            blacksmith_budget_usd: 0,
            offline_timeout_sec: 300,
            github_enabled: false,
            github_jobs: 0,
            free_slots: 0,
            mac_label: mac_label.to_string(),
            overflow_label: overflow_label.to_string(),
            updated_at: now,
        };
        self.push(&payload, PublishReason::Offline, now).await
    }
}

pub fn mac_label_from(providers: &[Provider]) -> String {
    local_label(providers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    #[test]
    fn optional_standby_publishes_even_when_the_local_label_stays_the_same() {
        let mut cfg = Config::default();
        cfg.router.free_pool = Some(crate::config::FreePool::for_owner(true));
        for (enabled, interval) in [(false, 60), (true, 30)] {
            cfg.router.pool_standby = enabled;
            let mut planner = PublishPlanner::for_router(&cfg.router);
            let state = payload(2, "self-hosted", 100);
            planner.mark_published(state.clone(), 100);
            assert_eq!(planner.plan(&state, 99 + interval, false, false), None);
            assert_eq!(
                planner.plan(&state, 100 + interval, false, false),
                Some(PublishReason::Heartbeat)
            );
        }
    }

    #[test]
    fn github_auto_shares_only_capacity_and_refreshes_unchanged_slots() {
        let mut config = Config::default();
        config.router.github_auto = true;
        let mut planner = PublishPlanner::for_router(&config.router);
        let mut state = payload(2, "ubuntu-latest", 100);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&state.availability_json()).unwrap(),
            serde_json::json!({"version":1,"free_slots":2,"updated_at":100,"mac_label":state.mac_label,"offline":false})
        );
        planner.mark_published(state.clone(), 100);
        state.updated_at = 127;
        assert!(planner.plan(&state, 127, false, false).is_none());
        assert_eq!(
            planner.plan(&state, 130, false, false),
            Some(PublishReason::Heartbeat)
        );
        state.offline = true;
        assert_eq!(
            planner.plan(&state, 127, false, false),
            Some(PublishReason::Change)
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&state.availability_json()).unwrap()
                ["free_slots"],
            0
        );
    }
    use crate::github::{MockGithub, UpsertOutcome};

    fn payload(slots: u32, overflow: &str, at: u64) -> RouterPayload {
        RouterPayload {
            capacity: Capacity::default(),
            billing_at: 0,
            offline: false,
            org_variable: false,
            blacksmith_budget_usd: 0,
            offline_timeout_sec: 300,
            github_enabled: false,
            github_jobs: 0,
            free_slots: slots,
            mac_label: "minirunner-linux".into(),
            overflow_label: overflow.into(),
            updated_at: at,
        }
    }

    #[test]
    fn fallback_stays_on_github_at_any_usage() {
        let providers = Config::default().providers;
        let under = BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: 100.0,
            included_minutes: 2_000.0,
            percent: 5.0,
        };
        assert_eq!(select_overflow(&providers, &under).label, "ubuntu-latest");

        let exact_cap = BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: 1_600.0,
            included_minutes: 2_000.0,
            percent: 80.0,
        };
        assert_eq!(
            select_overflow(&providers, &exact_cap).label,
            "ubuntu-latest"
        );

        let over = BillingUsage::Available {
            gross_amount: None,
            net_amount: None,
            used_minutes: 1_900.0,
            included_minutes: 2_000.0,
            percent: 95.0,
        };
        let selected = select_overflow(&providers, &over);
        assert_eq!(selected.kind, "github_free");
        assert_eq!(selected.provider_name, "GitHub Actions");

        let unknown = BillingUsage::Unavailable {
            reason: "endpoint unavailable".into(),
        };
        assert_eq!(select_overflow(&providers, &unknown).label, "ubuntu-latest");
    }

    #[test]
    fn slim_refreshes_free_slots_within_the_probe_window() {
        let mut cfg = Config::default().router;
        cfg.publish_state = true;
        let mut planner = PublishPlanner::for_router(&cfg);
        let free = payload(1, "ubuntu-latest", 100);
        planner.mark_published(free.clone(), 100);
        assert_eq!(planner.plan(&free, 109, false, false), None);
        assert_eq!(
            planner.plan(&free, 110, false, false),
            Some(PublishReason::Heartbeat)
        );
        let full = payload(0, "ubuntu-latest", 111);
        planner.mark_published(full.clone(), 111);
        assert_eq!(planner.plan(&full, 121, false, false), None);
        let mut capped = full;
        capped.capacity.github = Some(1);
        planner.mark_published(capped.clone(), 111);
        assert_eq!(
            planner.plan(&capped, 141, false, false),
            Some(PublishReason::Heartbeat)
        );
    }

    #[test]
    fn planner_pushes_on_change_heartbeat_and_shutdown() {
        let mut planner = PublishPlanner::new(120, true);
        let first = payload(1, "ubuntu-latest", 1_000);
        assert_eq!(
            planner.plan(&first, 1_000, false, false),
            Some(PublishReason::Initial)
        );
        planner.mark_published(first.clone(), 1_000);

        assert_eq!(planner.plan(&first, 1_010, false, false), None);
        let changed = payload(0, "ubuntu-latest", 1_020);
        assert_eq!(
            planner.plan(&changed, 1_020, false, false),
            Some(PublishReason::Change)
        );
        planner.mark_published(changed.clone(), 1_020);

        let overflow = payload(0, "ubuntu-24.04", 1_030);
        assert_eq!(
            planner.plan(&overflow, 1_030, false, false),
            Some(PublishReason::Change)
        );
        planner.mark_published(overflow.clone(), 1_030);

        assert_eq!(planner.plan(&overflow, 1_149, false, false), None);
        assert_eq!(
            planner.plan(&overflow, 1_150, false, false),
            Some(PublishReason::Heartbeat)
        );
        assert_eq!(
            planner.plan(&overflow, 1_040, false, true),
            Some(PublishReason::Offline)
        );
        assert_eq!(
            planner.plan(&overflow, 1_040, true, false),
            Some(PublishReason::Manual)
        );

        let mut quiet = PublishPlanner::new(120, false);
        quiet.mark_published(first.clone(), 1_000);
        assert_eq!(quiet.plan(&changed, 1_010, false, false), None);
        assert_eq!(
            quiet.plan(&changed, 1_120, false, false),
            Some(PublishReason::Change)
        );
    }

    #[test]
    fn route_decision_matches_the_workflow_timeout() {
        let fresh = payload(2, "ubuntu-latest", 1_000).to_json();
        assert_eq!(decide_route(Some(&fresh), 1_300, 300), RouteTarget::Mac);
        assert_eq!(
            decide_route(Some(&fresh), 1_301, 300),
            RouteTarget::Fallback
        );
        let empty_slots = payload(0, "ubuntu-latest", 1_300).to_json();
        assert_eq!(
            decide_route(Some(&empty_slots), 1_300, 300),
            RouteTarget::Fallback
        );
        let mut available = payload(0, "ubuntu-latest", 1_300);
        available.github_enabled = true;
        available.billing_at = 1_300;
        available.github_jobs = 1;
        assert_eq!(
            decide_route(Some(&available.to_json()), 1_300, 300),
            RouteTarget::Overflow
        );
        available.capacity.github = Some(1);
        for at in [None, Some(1_239), Some(1_301)] {
            available.capacity.sampled_at = at;
            assert_eq!(
                decide_route(Some(&available.to_json()), 1_300, 300),
                RouteTarget::Fallback
            );
        }
        available.capacity.sampled_at = Some(1_240);
        assert_eq!(
            decide_route(Some(&available.to_json()), 1_300, 300),
            RouteTarget::Overflow
        );
        available.github_jobs = 0;
        assert_eq!(
            decide_route(Some(&available.to_json()), 1_300, 300),
            RouteTarget::Fallback
        );
        assert_eq!(decide_route(None, 1_300, 300), RouteTarget::Fallback);
        assert_eq!(
            decide_route(Some("not-json"), 1_300, 300),
            RouteTarget::Fallback
        );
        assert_eq!(decide_route(Some("  "), 1_300, 300), RouteTarget::Fallback);
    }

    #[tokio::test]
    async fn publisher_writes_state_and_offline_zero_slots() {
        let github = MockGithub::default();
        let mut publisher = StatePublisher::new(github, "MINIRUNNER_STATE");
        let initial = payload(2, "ubuntu-latest", 1_000);
        let record = publisher
            .push(&initial, PublishReason::Initial, 1_000)
            .await
            .unwrap();
        assert!(record.ok);
        assert_eq!(record.detail, UpsertOutcome::Created.as_str());

        let offline = publisher
            .push_offline("minirunner-linux", "ubuntu-latest", 1_010)
            .await
            .unwrap();
        assert_eq!(offline.free_slots, 0);
        assert_eq!(offline.reason, "offline");
        let stored = publisher.github().variable("MINIRUNNER_STATE").unwrap();
        let parsed: RouterPayload = serde_json::from_str(&stored).unwrap();
        assert_eq!(parsed.free_slots, 0);
        assert_eq!(parsed.mac_label, "minirunner-linux");
        assert_eq!(parsed.overflow_label, "ubuntu-latest");
        assert_eq!(parsed.updated_at, 1_010);
        assert_eq!(publisher.history().len(), 2);

        let again = publisher
            .push_offline("minirunner-linux", "ubuntu-latest", 1_020)
            .await
            .unwrap();
        assert_eq!(again.free_slots, 0);
        assert_eq!(again.overflow_label, "ubuntu-latest");
    }
}
