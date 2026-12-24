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
    let Some(snap) = &s.snapshot else {
        return col();
    };
    let active = &snap.config.router;
    if active.free_pool.is_some() {
        return free_pool::settings(s, snap, t);
    }
    if active.enabled || s.advanced_policy {
        let mut page = col().gap(14.);
        if !active.enabled {
            page = page.child(row().child(subtle(
                "hide-policy",
                visual::BACK,
                s.tr("Runner selection", "러너 선택"),
                t,
                |u, _| {
                    u.advanced_policy = false;
                    if let Some(snap) = &u.snapshot {
                        u.policy = snap.config.router.clone();
                        u.routing = Fields::new(&u.policy);
                    }
                    u.notice.clear();
                },
            )));
        }
        return page.child(advanced(s, t));
    }
    let auto = active.github_auto;
    let title = if auto {
        s.tr("GitHub Auto", "GitHub 자동 배정")
    } else {
        s.tr("This Mac only", "이 Mac만")
    };
    let mut current = panel(t).gap(16.).child(
        row()
            .center_y()
            .gap(12.)
            .child(
                row()
                    .size(43., 43.)
                    .center()
                    .radius(12.)
                    .fill(t.indicator.alpha(0.12))
                    .child(icon(
                        if auto { visual::ROUTE } else { visual::MAC },
                        23.,
                        t.indicator,
                    )),
            )
            .child(
                col()
                    .grow(1.)
                    .gap(4.)
                    .child(heading(t, title))
                    .child(caption(t, s.tr("Current configuration", "현재 설정"))),
            )
            .child(button(
                "workflow",
                s.tr("Open workflow", "워크플로 열기"),
                t,
                |u, _| {
                    workflow::select(u, 0);
                    workflow::switch(u, true);
                },
            )),
    );
    if auto {
        current = current
            .child(visual::rule(t))
            .child(activity::signal(s, snap, t));
    }
    let mut page = col().gap(18.).child(current);
    let explanation = if auto {
        s.tr("New jobs use available slots first. After 90 seconds without an update, Auto sends jobs to GitHub. A missing or invalid variable stops the check.",
            "새 작업은 이 Mac의 여유 슬롯부터 사용합니다. 90초 동안 갱신되지 않으면 GitHub에서 실행합니다. 변수가 없거나 형식이 잘못되면 배정을 중단합니다.")
    } else {
        s.tr("Jobs with this Mac’s label wait in GitHub until a local slot opens. Use GitHub Auto to send overflow to ubuntu-latest.",
            "이 Mac 라벨이 붙은 작업은 여유 슬롯이 생길 때까지 GitHub에서 대기합니다. 자동 배정을 사용하면 남은 작업은 ubuntu-latest에서 실행됩니다.")
    };
    let node = |mark: &str, name: &str, value: &str| {
        col()
            .grow(1.)
            .flex_basis(0.)
            .min_w(0.)
            .gap(9.)
            .child(
                row()
                    .gap(7.)
                    .center_y()
                    .child(icon(mark, 17., t.indicator))
                    .child(heading(t, name)),
            )
            .child(
                text(value)
                    .font(TextStyle::new(12.5, 490.).mono())
                    .color(t.text_secondary)
                    .truncate(),
            )
    };
    let mut diagram = panel(t)
        .gap(18.)
        .child(
            row()
                .gap(15.)
                .center_y()
                .child(node(
                    visual::FLOW,
                    "GitHub Actions",
                    if auto { "ubuntu-slim" } else { "runs-on" },
                ))
                .child(icon(visual::NEXT, 18., t.text_secondary))
                .child(node(
                    visual::MAC,
                    s.tr("This Mac", "이 Mac"),
                    &snap.config.local_label(),
                ))
                .child(icon(visual::NEXT, 18., t.text_secondary))
                .child(if auto {
                    node(
                        visual::ROUTE,
                        s.tr("Overflow", "여유 슬롯 부족"),
                        "ubuntu-latest",
                    )
                } else {
                    node(
                        visual::PAUSE,
                        s.tr("When busy", "여유 슬롯 부족"),
                        s.tr("Queue", "대기"),
                    )
                }),
        )
        .child(visual::rule(t))
        .child(caption(t, explanation));
    if auto {
        diagram=diagram.child(visual::hint(t,visual::ALERT,
            s.tr("Hosted jobs can cost money. Update existing workflows to the local label before disabling Auto.",
                "호스팅 작업에는 요금이 발생할 수 있습니다. 자동 배정을 끄기 전에 기존 워크플로를 로컬 라벨로 변경하세요.")));
    }
    page = page.child(diagram);
    if snap.workers.is_empty() {
        if !snap.config.github.repositories.is_empty() {
            page = page.child(row().child(button(
                "configure-pool",
                s.tr("Set up free pool", "무료 러너 풀 설정"),
                t,
                |u, _| {
                    open_setup(u, Some(false));
                    u.github.pool = true;
                },
            )));
        }
        if uses_pool(snap) || auto {
            page = page.child(row().child(primary(
                "configure-auto",
                if auto {
                    s.tr("Set up local only", "이 Mac만 사용하도록 설정")
                } else {
                    s.tr("Set up GitHub Auto", "GitHub 자동 배정 설정")
                },
                move |u, _| open_setup(u, Some(!auto)),
            )));
        }
    } else {
        page = page.child(visual::hint(
            t,
            visual::PAUSE,
            s.tr(
                "Pause and wait for runners to finish before changing GitHub access.",
                "GitHub 권한을 변경하려면 일시정지하고 러너가 모두 종료될 때까지 기다리세요.",
            ),
        ));
    }
    if !auto {
        page = page.child(visual::rule(t)).child(row().child(subtle(
            "advanced",
            visual::TOOLS,
            s.tr(
                "Advanced · Hybrid budgets and provider limits",
                "고급 · 하이브리드 예산과 공급자별 한도",
            ),
            t,
            |u, _| u.advanced_policy = true,
        )));
    }
    if !s.notice.is_empty() {
        page = page.child(caption(t, &s.notice));
    }
    page
}

fn uses_pool(snap: &Snapshot) -> bool {
    snap.config.runners.os_mode == minirunner_core::config::OsMode::Linux
        && snap.config.github.scope == Scope::Repo
}

fn advanced(s: &Ui, t: tok::Theme) -> El {
    let p = &s.policy;
    let caption = |label: &str| {
        text(label)
            .font(type_::LABEL)
            .color(t.text_secondary)
            .wrap()
    };
    let control = |key: &'static str, label: &str, on, toggle: fn(&mut Ui)| {
        row()
            .key(key)
            .role("switch")
            .checked(on)
            .focusable(true)
            .label(label)
            .center_y()
            .gap(10.)
            .py(5.)
            .px(6.)
            .radius(8.)
            .hover(t.hover)
            .on_press(move |u: &mut Ui, _: &mut Tx| {
                toggle(u);
                u.notice.clear();
            })
            .child(
                text(label)
                    .font(type_::BODY)
                    .color(t.text)
                    .min_w(0.)
                    .grow(1.)
                    .wrap(),
            )
            .child(
                row()
                    .size(36., 22.)
                    .radius(11.)
                    .fill(if on { brand() } else { t.control_off })
                    .motion(tok::motion::SNAPPY)
                    .child(
                        rune::el()
                            .key("knob")
                            .size(18., 18.)
                            .absolute(if on { 16. } else { 2. }, 2.)
                            .fill(rune::Color::WHITE)
                            .radius(9.)
                            .shadow(1., 2., t.shadow)
                            .motion(tok::motion::SNAPPY),
                    ),
            )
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
    let mut panel = panel(t)
        .gap(11.)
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
    panel = panel.child(caption(charges)).child(row().child(primary(
        "save-priority",
        s.tr("Save priority", "배정 설정 저장"),
        save,
    )));
    if !s.notice.is_empty() {
        panel = panel.child(caption(&s.notice));
    }
    panel
}

pub(super) fn providers(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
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
    let mut panel = col()
        .gap(12.)
        .child(heading(s.tr("Provider usage", "공급자별 사용량")))
        .child(providers)
        .child(note(source));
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
