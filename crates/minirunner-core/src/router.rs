//! `MINIRUNNER_STATE` publisher and the 3-tier overflow selector.
//!
//! Tier 1 is the local Mac label (`free_slots` in the payload).
//! Tier 2 is the `github_free` provider while monthly usage stays under its cap.
//! Tier 3 is the next `label` provider (Blacksmith, Depot, WarpBuild, …). No provider API key is required.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{local_label, Provider, ProviderKind};
use crate::github::{BillingUsage, GithubApi, GithubError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterPayload {
    pub free_slots: u32,
    pub mac_label: String,
    pub overflow_label: String,
    pub updated_at: u64,
}

impl RouterPayload {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn materially_eq(&self, other: &Self) -> bool {
        self.free_slots == other.free_slots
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
    last_published: Option<RouterPayload>,
    last_success_unix: Option<u64>,
    heartbeat_interval_sec: u64,
    push_on_change: bool,
}

impl PublishPlanner {
    pub fn new(heartbeat_interval_sec: u64, push_on_change: bool) -> Self {
        Self {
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
            if now.saturating_sub(last) >= self.heartbeat_interval_sec {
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

/// Walk `[[providers]]` in priority order, skipping the local machine.
/// `github_free` is eligible while usage is under its cap, or when usage cannot be measured.
/// The next `label` provider is used once the free-minute cap is crossed.
pub fn select_overflow(providers: &[Provider], billing: &BillingUsage) -> OverflowSelection {
    for provider in providers {
        match provider.kind {
            ProviderKind::Local => continue,
            ProviderKind::GithubFree => {
                let cap = provider.monthly_cap_percent.unwrap_or(80) as f64;
                let eligible = match billing {
                    BillingUsage::Available { percent, .. } => *percent < cap,
                    BillingUsage::Unavailable { .. } => true,
                };
                if eligible {
                    return OverflowSelection {
                        label: provider.label.clone(),
                        provider_name: provider.name.clone(),
                        kind: provider.kind.as_str().into(),
                    };
                }
            }
            ProviderKind::Label => {
                return OverflowSelection {
                    label: provider.label.clone(),
                    provider_name: provider.name.clone(),
                    kind: provider.kind.as_str().into(),
                };
            }
        }
    }
    OverflowSelection {
        label: "ubuntu-latest".into(),
        provider_name: "fallback".into(),
        kind: "fallback".into(),
    }
}

pub fn decide_route(raw_json: Option<&str>, now: u64, offline_timeout_sec: u64) -> RouteTarget {
    let Some(raw) = raw_json.map(str::trim).filter(|value| !value.is_empty()) else {
        return RouteTarget::Fallback;
    };
    let Ok(state) = serde_json::from_str::<RouterPayload>(raw) else {
        return RouteTarget::Fallback;
    };
    if now.saturating_sub(state.updated_at) > offline_timeout_sec {
        return RouteTarget::Overflow;
    }
    if state.free_slots > 0 {
        RouteTarget::Mac
    } else {
        RouteTarget::Overflow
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
    use crate::github::{MockGithub, UpsertOutcome};

    fn payload(slots: u32, overflow: &str, at: u64) -> RouterPayload {
        RouterPayload {
            free_slots: slots,
            mac_label: "minirunner-linux".into(),
            overflow_label: overflow.into(),
            updated_at: at,
        }
    }

    #[test]
    fn three_tier_selection_respects_order_and_cap() {
        let providers = Config::default().providers;
        let under = BillingUsage::Available {
            net_amount: None,
            used_minutes: 100.0,
            included_minutes: 2_000.0,
            percent: 5.0,
        };
        assert_eq!(select_overflow(&providers, &under).label, "ubuntu-latest");

        let exact_cap = BillingUsage::Available {
            net_amount: None,
            used_minutes: 1_600.0,
            included_minutes: 2_000.0,
            percent: 80.0,
        };
        assert_eq!(
            select_overflow(&providers, &exact_cap).label,
            "blacksmith-4vcpu-ubuntu-2404"
        );

        let over = BillingUsage::Available {
            net_amount: None,
            used_minutes: 1_900.0,
            included_minutes: 2_000.0,
            percent: 95.0,
        };
        let selected = select_overflow(&providers, &over);
        assert_eq!(selected.kind, "label");
        assert_eq!(selected.provider_name, "Blacksmith");

        let unknown = BillingUsage::Unavailable {
            reason: "endpoint unavailable".into(),
        };
        assert_eq!(select_overflow(&providers, &unknown).label, "ubuntu-latest");

        let mut reversed = providers.clone();
        reversed.swap(1, 2);
        assert_eq!(
            select_overflow(&reversed, &under).label,
            "blacksmith-4vcpu-ubuntu-2404"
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

        let overflow = payload(0, "blacksmith-4vcpu-ubuntu-2404", 1_030);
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
            RouteTarget::Overflow
        );
        let empty_slots = payload(0, "blacksmith-4vcpu-ubuntu-2404", 1_300).to_json();
        assert_eq!(
            decide_route(Some(&empty_slots), 1_300, 300),
            RouteTarget::Overflow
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
            .push_offline("minirunner-linux", "blacksmith-4vcpu-ubuntu-2404", 1_020)
            .await
            .unwrap();
        assert_eq!(again.free_slots, 0);
        assert_eq!(again.overflow_label, "blacksmith-4vcpu-ubuntu-2404");
    }
}
