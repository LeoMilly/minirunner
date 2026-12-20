use super::*;
use minirunner_core::config::RouterConfig;
use minirunner_core::github::JobCounts;

pub(super) struct Fields {
    github: TextEdit,
    blacksmith: TextEdit,
    budget: TextEdit,
    wait: TextEdit,
}

impl Fields {
    pub fn new(p: &RouterConfig) -> Self {
        let limit = |n: Option<u32>| TextEdit::new(n.map(|v| v.to_string()).unwrap_or_default());
        Self {
            github: limit(p.github_max_concurrent),
            blacksmith: limit(p.blacksmith_max_concurrent),
            budget: TextEdit::new(p.blacksmith_budget_usd.to_string()),
            wait: TextEdit::new(p.retry_seconds.to_string()),
        }
    }

    fn apply(&self, p: &RouterConfig) -> Option<RouterConfig> {
        fn limit(edit: &TextEdit) -> Option<Option<u32>> {
            let value = edit.text.trim();
            if value.is_empty() {
                return Some(None);
            }
            value.parse::<u32>().ok().filter(|n| *n <= 256).map(Some)
        }
        Some(RouterConfig {
            github_max_concurrent: limit(&self.github)?,
            blacksmith_max_concurrent: limit(&self.blacksmith)?,
            blacksmith_budget_usd: self
                .budget
                .text
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 100_000)?,
            retry_seconds: self
                .wait
                .text
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 15)?,
            blacksmith_offline: p.blacksmith_enabled && p.publish_state && p.blacksmith_offline,
            ..p.clone()
        })
    }
}

fn save(u: &mut Ui, _: &mut Tx) {
    let Some(policy) = u.routing.apply(&u.policy) else {
        u.notice = u
            .tr(
                "Use whole numbers. Limits 0–256, wait 0–15 seconds, budget 0–100,000 USD.",
                "정수로 입력하세요. 한도 0~256개, 대기 0~15초, 월 예산 0~100,000달러입니다.",
            )
            .into();
        return;
    };
    match u.host.save_policy(policy.clone()) {
        Ok(()) => {
            u.hybrid = policy.enabled;
            u.policy = policy;
            u.notice = u
                .tr(
                    "Saved for all connected repositories.",
                    "연결된 모든 저장소에 적용했습니다.",
                )
                .into();
        }
        Err(e) => u.notice = e,
    }
}

pub(super) fn settings(s: &Ui, t: tok::Theme) -> El {
    let p = &s.policy;
    let caption = |label: &str| {
        text(label)
            .font(type_::LABEL)
            .color(t.text_secondary)
            .wrap()
    };
    let control = |key, label: &str, on, toggle: fn(&mut Ui)| {
        row()
            .gap(8.)
            .center_y()
            .child(text(label).font(type_::BODY).color(t.text).grow(1.))
            .child(button(
                key,
                if on {
                    s.tr("●  On", "●  켜짐")
                } else {
                    s.tr("○  Off", "○  꺼짐")
                },
                t,
                move |u, _| {
                    toggle(u);
                    u.notice.clear();
                },
            ))
    };
    let number = |label: &str, content: El| {
        col()
            .grow(1.)
            .flex_basis(0.)
            .gap(6.)
            .child(caption(label))
            .child(content)
    };
    let limits = row()
        .gap(12.)
        .child(number(
            s.tr("GitHub limit", "GitHub 동시 한도"),
            field("gh-limit", &s.routing.github, t, |u| &mut u.routing.github),
        ))
        .child(number(
            s.tr("Blacksmith limit", "Blacksmith 동시 한도"),
            field("bs-limit", &s.routing.blacksmith, t, |u| {
                &mut u.routing.blacksmith
            }),
        ))
        .child(number(
            s.tr("Blacksmith USD/mo", "Blacksmith 월 예산 ($)"),
            field("budget", &s.routing.budget, t, |u| &mut u.routing.budget),
        ))
        .child(number(
            s.tr("Wait (0–15 sec)", "배정 전 대기 (0~15초)"),
            field("retry", &s.routing.wait, t, |u| &mut u.routing.wait),
        ));
    let policy_help = s.tr(
        "Blank limits use budget only. Zero blocks new assignments. Capped providers require fresh queue data.",
        "한도를 비우면 예산만 적용하고, 0이면 배정하지 않습니다. 한도를 지정하면 최신 대기열이 확인될 때만 배정합니다.",
    );
    let mut panel = col()
        .gap(10.)
        .child(control(
            "master",
            s.tr("Hybrid routing", "하이브리드 배정"),
            p.enabled,
            |u| u.policy.enabled = !u.policy.enabled,
        ))
        .child(control(
            "mac-first",
            s.tr("1   This Mac · automatic scaling", "1   이 Mac · 자동 확장"),
            p.mac_enabled,
            |u| u.policy.mac_enabled = !u.policy.mac_enabled,
        ))
        .child(control(
            "gh-free",
            s.tr(
                "2   GitHub · estimated free credit",
                "2   GitHub · 예상 무료 잔액 범위",
            ),
            p.github_enabled,
            |u| u.policy.github_enabled = !u.policy.github_enabled,
        ))
        .child(control(
            "bs",
            s.tr(
                "3   Blacksmith · paid, organization only",
                "3   Blacksmith · 유료, 조직 저장소 전용",
            ),
            p.blacksmith_enabled,
            |u| u.policy.blacksmith_enabled = !u.policy.blacksmith_enabled,
        ))
        .child(limits)
        .child(caption(policy_help))
        .child(control(
            "heartbeat",
            s.tr("Publish state for slim routing", "slim 배정용 상태 게시"),
            p.publish_state,
            |u| u.policy.publish_state = !u.policy.publish_state,
        ));
    if p.blacksmith_enabled && p.publish_state {
        panel = panel.child(control(
            "bs-offline",
            s.tr(
                "Allow paid offline fallback · also requires repository opt-in",
                "Mac 오프라인 시 유료 배정 · 저장소에서도 별도 허용 필요",
            ),
            p.blacksmith_offline,
            |u| u.policy.blacksmith_offline = !u.policy.blacksmith_offline,
        ));
    }
    let charges = s.tr(
        "Each hosted build reserves 31 minutes. The slim check can incur charges. Set a spending limit with each provider.",
        "외부 빌드마다 31분을 예약합니다. slim 확인 작업에도 비용이 들 수 있습니다. 공급자별로 지출 한도를 설정하세요.",
    );
    panel = panel.child(caption(charges)).child(button(
        "save-priority",
        s.tr("Save priority", "배정 설정 저장"),
        t,
        save,
    ));
    if !s.notice.is_empty() {
        panel = panel.child(caption(&s.notice));
    }
    panel
}

pub(super) fn overview(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let p = &snap.config.router;
    let heading = |label: &str| text(label).font(TextStyle::new(16., 600.)).color(t.text);
    let note = |label: &str| {
        text(label)
            .font(type_::LABEL)
            .color(t.text_secondary)
            .wrap()
    };
    let count = |value: Option<u32>| value.map_or_else(|| "—".into(), |n| n.to_string());
    let provider = |name: &str,
                    jobs: Option<JobCounts>,
                    held: Option<u32>,
                    limit: Option<u32>,
                    enabled: bool| {
        let limit = if !enabled {
            s.tr("Off", "꺼짐").to_string()
        } else {
            limit.map_or_else(
                || s.tr("Budget", "예산 기준").to_string(),
                |n| n.to_string(),
            )
        };
        row()
            .gap(8.)
            .center_y()
            .child(text(name).font(type_::BODY).color(t.text).w(142.))
            .child(value(count(jobs.map(|j| j.running)), t))
            .child(value(count(jobs.map(|j| j.queued)), t))
            .child(value(count(held), t))
            .child(value(limit, t))
    };
    let host = snap.hosted_jobs;
    let held = snap.reservations;
    let local_queue = snap.local_queued.and_then(|n| u32::try_from(n).ok());
    let local = row()
        .gap(8.)
        .center_y()
        .child(
            text(s.tr("This Mac", "이 Mac"))
                .font(type_::BODY)
                .color(t.text)
                .w(142.),
        )
        .child(value(snap.active_slots.to_string(), t))
        .child(value(count(local_queue), t))
        .child(value(count(held.map(|r| r.local)), t))
        .child(value(snap.concurrency_cap.to_string(), t));
    let available = if snap.config.github.repositories.is_empty() {
        s.tr("Available", "배정 가능")
    } else {
        s.tr("Launch slots", "추가 생성 가능")
    };
    let metrics = row()
        .gap(10.)
        .child(metric(
            s.tr("Running", "실행 중"),
            snap.active_slots.to_string(),
            t,
        ))
        .child(metric(
            s.tr("Idle workers", "유휴 러너"),
            snap.idle_slots.to_string(),
            t,
        ))
        .child(metric(available, snap.free_slots.to_string(), t))
        .child(metric(
            s.tr("Limit / max", "현재 한도 / 최대"),
            format!("{} / {}", snap.concurrency_cap, snap.max_concurrent),
            t,
        ));
    let labels = row()
        .gap(8.)
        .center_y()
        .child(note(s.tr("Provider", "공급자")).w(142.))
        .child(note(s.tr("Running", "실행 중")).grow(1.).flex_basis(0.))
        .child(note(s.tr("Queued", "대기")).grow(1.).flex_basis(0.))
        .child(note(s.tr("Reserved", "예약")).grow(1.).flex_basis(0.))
        .child(note(s.tr("Limit", "동시 한도")).grow(1.).flex_basis(0.));
    let providers = col()
        .gap(12.)
        .px(16.)
        .py(14.)
        .radius(12.)
        .fill(t.card)
        .child(labels)
        .child(local)
        .child(provider(
            "GitHub",
            host.map(|j| j.github),
            held.map(|r| r.github),
            p.github_max_concurrent,
            p.enabled && p.github_enabled,
        ))
        .child(provider(
            "Blacksmith",
            host.map(|j| j.blacksmith),
            held.map(|r| r.external),
            p.blacksmith_max_concurrent,
            p.enabled && p.blacksmith_enabled,
        ));
    let source = if p.publish_state {
        s.tr(
            "Queue counts come from GitHub Actions. See the shared ledger for reservations. A dash means unavailable.",
            "대기 수는 GitHub Actions 기준입니다. 예약은 공유 장부에서 확인하세요. 확인할 수 없는 값은 —로 표시합니다.",
        )
    } else {
        s.tr(
            "Queue counts come from GitHub Actions. Reservations cover the last 120 seconds. A dash means unavailable.",
            "대기 수는 GitHub Actions 기준이며 예약은 최근 120초간 집계합니다. 확인할 수 없는 값은 —로 표시합니다.",
        )
    };
    let resources = row()
        .gap(10.)
        .child(metric("CPU", format!("{:.0}%", snap.cpu_percent), t))
        .child(metric(
            s.tr("Memory", "메모리"),
            format!("{:.0}%", snap.mem_used_percent),
            t,
        ))
        .child(metric(
            s.tr("Disk free", "디스크 여유 공간"),
            format!("{:.1} GB", snap.disk_free_gb),
            t,
        ));
    let mut panel = col()
        .gap(12.)
        .child(metrics)
        .child(heading(s.tr("Connected repositories", "연결된 저장소")))
        .child(providers)
        .child(note(source))
        .child(heading(s.tr("This Mac", "이 Mac")))
        .child(resources);
    if let Some(minutes) = snap.billing_used_minutes {
        let bill = snap
            .billing_net_amount
            .map_or_else(|| "—".into(), |v| format!("USD {v:.2}"));
        panel = panel.child(line(
            s.tr(
                "Monthly Actions minutes / net compute cost",
                "월간 Actions 사용 시간 / 순 컴퓨팅 비용",
            ),
            &format!("{minutes:.0} min  /  {bill}"),
            t,
        ));
    } else if p.enabled && p.github_enabled {
        let message = if p.publish_state {
            s.tr(
                "Monthly usage unavailable here. Slim checks billing separately.",
                "이 Mac에서 월 사용량을 확인할 수 없습니다. slim은 별도로 조회합니다.",
            )
        } else {
            s.tr(
                "Monthly usage unavailable. Hosted assignments are on hold.",
                "월 사용량을 확인할 수 없어 외부 배정을 보류합니다.",
            )
        };
        panel = panel.child(note(message));
    }
    panel.child(line("runs-on", &snap.mac_label, t))
}

fn value(label: String, t: tok::Theme) -> El {
    text(label)
        .font(type_::BODY)
        .color(t.text)
        .grow(1.)
        .flex_basis(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_fields_keep_budget_only_distinct_from_zero() {
        let policy = RouterConfig::default();
        let mut fields = Fields::new(&policy);
        assert_eq!(fields.apply(&policy), Some(policy.clone()));
        fields.github = TextEdit::new("0");
        fields.blacksmith = TextEdit::new("1");
        let changed = fields.apply(&policy).unwrap();
        assert_eq!(changed.github_max_concurrent, Some(0));
        assert_eq!(changed.blacksmith_max_concurrent, Some(1));
        for value in ["-1", "257", "1.5", "unknown"] {
            fields.github = TextEdit::new(value);
            assert!(fields.apply(&policy).is_none());
        }
        fields.github = TextEdit::new("");
        fields.wait = TextEdit::new("16");
        assert!(fields.apply(&policy).is_none());
    }
}
