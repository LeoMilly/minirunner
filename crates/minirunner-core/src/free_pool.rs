//! Choose the next runs-on label on the Mac. No credentials, usage data or
//! executable expressions are sent to the repository variable.
use crate::config::FreePool;
use crate::github::{BillingUsage, HostedJobs};
use crate::timeutil::year_month;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VARIABLE: &str = "MINIRUNNER";
pub const MAC_VARIABLE: &str = "MINIRUNNER_MAC";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MacState {
    Online,
    Offline,
    Paused,
}

/// The Worker uses GitHub's updated_at as its clock. The local timestamp
/// changes on each heartbeat and also identifies restarts during a check.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MacSignal {
    pub v: u8,
    pub state: MacState,
    pub at: u64,
    pub repo: String,
    pub app: u64,
    pub installation: u64,
    pub github: bool,
    pub blacksmith: bool,
}

impl MacSignal {
    pub fn new(cfg: &crate::Config, state: MacState, at: u64) -> Result<Self, String> {
        let p = cfg
            .router
            .free_pool
            .filter(|p| p.hosted() && cfg.router.pool_standby)
            .ok_or("Offline standby is disabled.")?;
        Ok(Self {
            v: 1,
            state,
            at,
            repo: cfg.github.target.clone(),
            app: crate::app_setup::numeric(&cfg.github.app_id)?,
            installation: crate::app_setup::numeric(&cfg.github.installation_id)?,
            github: p.github,
            blacksmith: p.blacksmith,
        })
    }

    pub fn accepts_previous(&self, raw: &str) -> bool {
        serde_json::from_str::<Self>(raw).is_ok_and(|old| {
            old.v == 1
                && old.repo.eq_ignore_ascii_case(&self.repo)
                && ((old.app == self.app && old.installation == self.installation)
                    || old.state == MacState::Paused)
        })
    }
}
pub const LOCAL: &str = "self-hosted";
pub const GITHUB: &str = "ubuntu-latest";
pub const BLACKSMITH: &str = "blacksmith-2vcpu-ubuntu-2404";
pub const MAX_AGE: u64 = 120;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Off,
    #[default]
    Unknown,
    NoLimit,
    Exhausted,
    Busy,
    Ready,
}

impl Check {
    pub fn description(self, korean: bool) -> &'static str {
        match (self, korean) {
            (Self::Off, false) => "Off",
            (Self::Off, true) => "꺼짐",
            (Self::Unknown, false) => "Not verified",
            (Self::Unknown, true) => "확인 필요",
            (Self::NoLimit, false) => "Set a $0 hard limit",
            (Self::NoLimit, true) => "$0 차단 설정 필요",
            (Self::Exhausted, false) => "No free capacity",
            (Self::Exhausted, true) => "무료분 부족",
            (Self::Busy, false) => "At capacity",
            (Self::Busy, true) => "한도 도달",
            (Self::Ready, false) => "Available",
            (Self::Ready, true) => "사용 가능",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Checks {
    pub at: u64,
    pub github: Check,
    pub blacksmith: Check,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub checked_at: u64,
    pub github: Check,
    pub blacksmith: Check,
    pub label: String,
}

fn fresh(at: u64, now: u64) -> bool {
    at != 0
        && now.checked_sub(at).is_some_and(|age| age <= MAX_AGE)
        && year_month(at) == year_month(now)
}

impl Decision {
    /// An old snapshot cannot promise that a provider is still available.
    /// Keep the actual last publication in sync_history for troubleshooting.
    pub fn expire(&mut self, now: u64, queue_known: bool) {
        if !queue_known || !fresh(self.checked_at, now) {
            for check in [&mut self.github, &mut self.blacksmith] {
                if *check != Check::Off {
                    *check = Check::Unknown;
                }
            }
            self.label = LOCAL.into();
        }
    }
}

impl Checks {
    pub fn decide(
        self,
        policy: FreePool,
        now: u64,
        local_slots: u32,
        activity: Option<HostedJobs>,
        paused: bool,
    ) -> Decision {
        let current = fresh(self.at, now);
        let check = |on: bool, state: Check| {
            if !on {
                Check::Off
            } else if !current || activity.is_none() {
                Check::Unknown
            } else {
                state
            }
        };
        let mut github = check(policy.github, self.github);
        let mut blacksmith = check(policy.blacksmith, self.blacksmith);
        // A shared variable is not a reservation. Limit each source to one
        // observed in-flight job before trying the next source.
        if let Some(jobs) = activity {
            if github == Check::Ready && (jobs.github.running > 0 || jobs.github.queued > 0) {
                github = Check::Busy;
            }
            if blacksmith == Check::Ready
                && (jobs.blacksmith.running > 0 || jobs.blacksmith.queued > 0)
            {
                blacksmith = Check::Busy;
            }
        }
        let label = if paused || local_slots > 0 {
            LOCAL
        } else if github == Check::Ready {
            GITHUB
        } else if blacksmith == Check::Ready {
            BLACKSMITH
        } else {
            LOCAL
        };
        Decision {
            checked_at: self.at,
            github,
            blacksmith,
            label: label.into(),
        }
    }
}

/// The conservative GitHub Free allowance, in thousandths of a dollar.
/// Reserve one entire default 6h Linux job plus rounding. The provider's
/// enforced zero budget remains essential when jobs start simultaneously.
pub fn github_credit(usage: &BillingUsage) -> Check {
    let BillingUsage::Available {
        gross_amount: Some(gross),
        net_amount: Some(net),
        ..
    } = usage
    else {
        return Check::Unknown;
    };
    if !gross.is_finite() || !net.is_finite() || *gross < 0. || *net < 0. {
        return Check::Unknown;
    }
    if *net != 0. || (*gross * 1000.).ceil() > 12_000. - 361. * 6. {
        return Check::Exhausted;
    }
    Check::Ready
}

pub fn github_zero_budget(data: &Value) -> bool {
    data["budgets"].as_array().is_some_and(|budgets| {
        budgets.iter().any(|b| {
            b["budget_scope"] == "organization"
                && b["budget_type"] == "ProductPricing"
                && b["budget_product_skus"]
                    .as_array()
                    .is_some_and(|skus| skus.iter().any(|s| s == "actions"))
                && b["budget_amount"].as_f64() == Some(0.)
                && b["prevent_further_usage"] == true
        })
    })
}

/// Parse only "blacksmith usage limits --group runners --format json".
/// Runtime minutes and weighted billing minutes are different quantities.
/// Use Blacksmith's own blocking decision rather than estimating the invoice.
pub fn blacksmith_limit(owner: &str, data: &Value) -> Check {
    if !data["org"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case(owner))
    {
        return Check::Unknown;
    }
    let Some(limits) = data["limits"].as_array() else {
        return Check::Unknown;
    };
    let [limit] = limits.as_slice() else {
        return Check::Unknown;
    };
    if limit["group"] != "runners" {
        return Check::Unknown;
    }
    if limit["set"] != true || limit["enforced"] != true || limit["limit_usd"].as_f64() != Some(0.)
    {
        return Check::NoLimit;
    }
    let Some(usage) = limit["usage"].as_array() else {
        return Check::Unknown;
    };
    let [row] = usage.as_slice() else {
        return Check::Unknown;
    };
    if row.get("member") != Some(&Value::Null)
        || limit["usage_count"].as_u64() != Some(1)
        || (!row["limit_usd"].is_null() && row["limit_usd"].as_f64() != Some(0.))
    {
        return Check::Unknown;
    }
    match (row["blocked"].as_bool(), row["spent_usd"].as_f64()) {
        (Some(true), _) => Check::Exhausted,
        (Some(false), Some(0.)) => Check::Ready,
        (Some(false), Some(n)) if n > 0. => Check::Exhausted,
        _ => Check::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const NOW: u64 = 1_790_000_000;

    #[test]
    fn choose_local_then_verified_hosts_then_queue_across_every_activity_combination() {
        let both = FreePool::for_owner(true);
        let cases = [
            Check::Unknown,
            Check::Off,
            Check::NoLimit,
            Check::Exhausted,
            Check::Ready,
        ];
        for github in cases {
            for blacksmith in cases {
                let checks = Checks {
                    at: NOW,
                    github,
                    blacksmith,
                };
                for running in [0, 1] {
                    for queued in [0, 1] {
                        let mut jobs = HostedJobs::default();
                        jobs.github.running = running;
                        jobs.blacksmith.queued = queued;
                        let choose = |slots, paused| {
                            checks.decide(both, NOW, slots, Some(jobs), paused).label
                        };
                        assert_eq!(choose(2, false), LOCAL);
                        assert_eq!(choose(1, false), LOCAL);
                        assert_eq!(choose(0, true), LOCAL);
                        let expected = if github == Check::Ready && running == 0 {
                            GITHUB
                        } else if blacksmith == Check::Ready && queued == 0 {
                            BLACKSMITH
                        } else {
                            LOCAL
                        };
                        assert_eq!(choose(0, false), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn stale_partial_or_unreviewed_observations_never_select_a_host() {
        let checks = Checks {
            at: NOW,
            github: Check::Ready,
            blacksmith: Check::Ready,
        };
        let policy = FreePool::for_owner(true);
        let jobs = Some(HostedJobs::default());
        assert_eq!(checks.decide(policy, NOW, 0, None, false).label, LOCAL);
        assert_eq!(
            checks
                .decide(FreePool::default(), NOW, 0, jobs, false)
                .label,
            LOCAL
        );
        assert_eq!(
            checks.decide(policy, NOW + MAX_AGE, 0, jobs, false).label,
            GITHUB
        );
        for now in [NOW - 1, NOW + MAX_AGE + 1] {
            assert_eq!(checks.decide(policy, now, 0, jobs, false).label, LOCAL);
        }
        let jan = crate::timeutil::ymd_hms_to_unix(2027, 1, 1, 0, 0, 0).unwrap();
        assert_eq!(
            Checks {
                at: jan - 1,
                ..checks
            }
            .decide(policy, jan, 0, jobs, false)
            .label,
            LOCAL
        );
    }

    #[test]
    fn cached_status_expires_on_a_missed_scan_stale_quota_or_month_change() {
        let jan = crate::timeutil::ymd_hms_to_unix(2027, 1, 1, 0, 0, 0).unwrap();
        let status = Decision {
            checked_at: jan - 30,
            github: Check::Ready,
            blacksmith: Check::Off,
            label: GITHUB.into(),
        };
        for (now, queue) in [
            (jan - 29, false),
            (jan - 31, true),
            (jan, true),
            (jan + MAX_AGE, true),
        ] {
            let mut copy = status.clone();
            copy.expire(now, queue);
            assert_eq!(
                (copy.github, copy.blacksmith, copy.label.as_str()),
                (Check::Unknown, Check::Off, LOCAL)
            );
        }
        let mut copy = status.clone();
        copy.expire(jan - 1, true);
        assert_eq!(copy, status);
    }

    #[test]
    fn github_needs_an_enforced_product_budget_and_verified_allowance() {
        let budget = json!({"budget_scope":"organization","budget_type":"ProductPricing",
            "budget_product_skus":["actions"],"budget_amount":0,"prevent_further_usage":true});
        assert!(github_zero_budget(&json!({"budgets":[budget]})));
        for (key, bad) in [
            ("budget_scope", json!("repository")),
            ("budget_product_skus", json!(["packages"])),
            ("prevent_further_usage", json!(false)),
            ("budget_type", json!("SkuPricing")),
            ("budget_amount", json!(10)),
        ] {
            let mut b = budget.clone();
            b[key] = bad;
            assert!(!github_zero_budget(&json!({"budgets":[b]})));
        }
        let usage = |gross, net| BillingUsage::Available {
            gross_amount: gross,
            net_amount: net,
            used_minutes: 0.,
            included_minutes: 2000.,
            percent: 0.,
        };
        assert_eq!(github_credit(&BillingUsage::default()), Check::Unknown);
        assert_eq!(github_credit(&usage(None, Some(0.))), Check::Unknown);
        assert_eq!(github_credit(&usage(Some(0.), None)), Check::Unknown);
        assert_eq!(
            github_credit(&usage(Some(f64::NAN), Some(0.))),
            Check::Unknown
        );
        assert_eq!(github_credit(&usage(Some(9.83), Some(0.))), Check::Ready);
        assert_eq!(
            github_credit(&usage(Some(9.835), Some(0.))),
            Check::Exhausted
        );
        assert_eq!(
            github_credit(&usage(Some(0.5), Some(0.01))),
            Check::Exhausted
        );
    }

    #[test]
    fn blacksmith_requires_the_correct_org_and_zero_dollar_blocking_runner_limit() {
        let data = json!({"org":"ACME","limits":[{"group":"runners","set":true,"enforced":true,
            "limit_usd":0,"usage_count":1,"usage":[{"member":null,"spent_usd":0,"blocked":false}]}]});
        assert_eq!(blacksmith_limit("acme", &data), Check::Ready);
        assert_eq!(blacksmith_limit("other", &data), Check::Unknown);
        for (path, value, expected) in [
            ("/limits/0/enforced", json!(false), Check::NoLimit),
            ("/limits/0/set", json!(false), Check::NoLimit),
            ("/limits/0/limit_usd", json!(100), Check::NoLimit),
            ("/limits/0/group", json!("total"), Check::Unknown),
            ("/limits/0/usage_count", json!(2), Check::Unknown),
            ("/limits/0/usage_count", json!(0), Check::Unknown),
            ("/limits/0/usage_count", Value::Null, Check::Unknown),
            ("/limits/0/usage", json!([]), Check::Unknown),
            ("/limits/0/usage/0/blocked", json!(true), Check::Exhausted),
            ("/limits/0/usage/0/blocked", Value::Null, Check::Unknown),
            ("/limits/0/usage/0/member", json!("user"), Check::Unknown),
            ("/limits/0/usage/0/spent_usd", json!(0.5), Check::Exhausted),
        ] {
            let mut bad = data.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert_eq!(blacksmith_limit("acme", &bad), expected);
        }
    }
}
