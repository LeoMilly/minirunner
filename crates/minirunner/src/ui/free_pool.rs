//! The published label is the last acknowledged GitHub value. A preferred
//! destination is never presented as published before the API call succeeds.
use super::*;
use minirunner_core::free_pool::{Check, BLACKSMITH, GITHUB, LOCAL, MAX_AGE};

fn published<'a>(s: &Ui, snap: &'a Snapshot) -> Option<&'a str> {
    if !s.supervisor_running {
        return None;
    }
    let sync = snap.sync_history.last()?;
    let age = activity::now(s, snap).checked_sub(sync.at_unix)?;
    (sync.ok && age <= MAX_AGE).then_some(sync.overflow_label.as_str())
}

fn display(s: &Ui, label: &str) -> &'static str {
    match label {
        GITHUB => "GitHub",
        BLACKSMITH => "Blacksmith",
        _ => s.tr("Self-hosted", "자체 호스팅"),
    }
}

pub(super) fn signal(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    if !snap.config.router.free_pool.is_some_and(|p| p.hosted()) {
        return visual::status(
            s.tr("Self-hosted only", "자체 호스팅 전용"),
            t.text_secondary,
        );
    }
    if let Some(label) = published(s, snap) {
        let age = activity::now(s, snap).saturating_sub(snap.sync_history.last().unwrap().at_unix);
        let target = display(s, label);
        let name = if s.korean {
            format!("다음 실행  ·  {target}  ·  {age}초 전 확인")
        } else {
            format!("Next run  ·  {target}  ·  checked {age}s ago")
        };
        return visual::status(&name, t.indicator);
    }
    let note = if !s.supervisor_running {
        s.tr(
            "Stopped. Check the last MINIRUNNER value.",
            "중지됨 · MINIRUNNER의 마지막 값을 확인하세요.",
        )
    } else if snap.sync_history.is_empty() {
        s.tr("Waiting to set MINIRUNNER…", "MINIRUNNER 게시 대기 중…")
    } else {
        s.tr(
            "Check MINIRUNNER and Variables access.",
            "MINIRUNNER 값과 Variables 권한을 확인하세요.",
        )
    };
    visual::status(note, visual::warning(t))
}

fn toggle_standby(u: &mut Ui, _: &mut Tx) {
    if u.busy {
        return;
    }
    let (Some(snapshot), Some(handle)) = (&u.snapshot, u.handle.clone()) else {
        return;
    };
    let enable = !snapshot.config.router.pool_standby;
    let host = Arc::clone(&u.host);
    u.busy = true;
    u.notice.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|rt| rt.block_on(host.set_standby(enable)));
        handle.update(move |u, _| {
            u.busy = false;
            match result {
                Ok(()) => {
                    u.policy.pool_standby = enable;
                    u.notice = if enable {
                        u.tr(
                            "Heartbeat enabled. Check the Worker separately.",
                            "신호 게시를 켰습니다. Worker 배포 상태는 별도로 확인하세요.",
                        )
                    } else {
                        u.tr(
                            "Check that MINIRUNNER_MAC is paused before shutting down.",
                            "종료 전에 MINIRUNNER_MAC이 paused인지 확인하세요.",
                        )
                    }
                    .into();
                }
                Err(e) => u.notice = e,
            }
        });
    });
}

pub(super) fn settings(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let selected = published(s, snap);
    let hosted = snap.config.router.free_pool.is_some_and(|p| p.hosted());
    let provider =
        |index: u32, name: &str, label: &str, mark: &str, status: &str, color: rune::Color| {
            let active = selected == Some(label);
            let accent = if active {
                t.indicator
            } else {
                t.text_secondary
            };
            let mut title = row()
                .gap(9.)
                .center_y()
                .child(text(name).font(TextStyle::new(14.5, 610.)).color(t.text));
            if active {
                title = title.child(
                    row()
                        .px(7.)
                        .h(20.)
                        .center()
                        .radius(6.)
                        .fill(t.indicator.alpha(0.12))
                        .child(
                            text(s.tr("Next", "다음 실행"))
                                .font(TextStyle::new(11.5, 610.))
                                .color(t.indicator),
                        ),
                );
            }
            row()
                .gap(12.)
                .center_y()
                .child(
                    text(format!("{index:02}"))
                        .font(TextStyle::new(12., 540.).mono())
                        .color(t.text_secondary),
                )
                .child(
                    row()
                        .size(38., 38.)
                        .center()
                        .radius(10.)
                        .fill(accent.alpha(0.1))
                        .child(icon(mark, 20., accent)),
                )
                .child(
                    col().gap(4.).grow(1.).min_w(0.).child(title).child(
                        text(label)
                            .font(TextStyle::new(12., 480.).mono())
                            .color(t.text_secondary)
                            .truncate(),
                    ),
                )
                .child(visual::status(status, color))
        };
    let active = s.supervisor_running && snap.now_unix > 0 && !snap.paused;
    let local = if !s.supervisor_running {
        s.tr("Stopped", "중지됨").to_owned()
    } else if snap.paused {
        s.tr("Paused", "일시정지").to_owned()
    } else if s.korean {
        format!("여유 {} / {}", snap.free_slots, snap.max_concurrent)
    } else {
        format!("{} / {} free", snap.free_slots, snap.max_concurrent)
    };
    let mut list = panel(t)
        .gap(15.)
        .child(
            row()
                .gap(12.)
                .center_y()
                .child(
                    col()
                        .grow(1.)
                        .gap(7.)
                        .child(heading(t, s.tr("Free runner pool", "무료 러너 풀")))
                        .child(signal(s, snap, t)),
                )
                .child(button(
                    "pool-workflow",
                    s.tr("Open workflow", "워크플로 열기"),
                    t,
                    |u, _| {
                        workflow::select(u, 0);
                        workflow::switch(u, true);
                    },
                )),
        )
        .child(visual::rule(t))
        .child(provider(
            1,
            s.tr("This Mac", "이 Mac"),
            LOCAL,
            visual::MAC,
            &local,
            if active && snap.free_slots > 0 {
                visual::good(t)
            } else {
                t.text_secondary
            },
        ));
    if let Some(status) = &snap.free_pool {
        for (index, name, label, mark, mut check) in [
            (2, "GitHub Actions", GITHUB, visual::BRANCH, status.github),
            (
                3,
                "Blacksmith",
                BLACKSMITH,
                visual::RUNNER,
                status.blacksmith,
            ),
        ] {
            if check != Check::Off
                && (!s.supervisor_running
                    || activity::now(s, snap)
                        .checked_sub(status.checked_at)
                        .is_none_or(|age| age > MAX_AGE))
            {
                check = Check::Unknown;
            }
            let color = match check {
                Check::Ready => visual::good(t),
                Check::Unknown | Check::NoLimit => visual::warning(t),
                _ => t.text_secondary,
            };
            list = list.child(visual::rule(t)).child(provider(
                index,
                name,
                label,
                mark,
                check.description(s.korean),
                color,
            ));
        }
    }
    let mut page = col().gap(16.).child(list);
    if hosted {
        let explanation = s.tr("The Mac checks availability and $0 spending limits before publishing the next label. Concurrent runs can read the same value. Queued jobs keep their label.",
            "Mac이 빈자리와 $0 초과 사용 차단을 확인하고 다음 실행 위치를 게시합니다. 동시에 시작한 실행은 같은 값을 볼 수 있습니다. 이미 대기 중인 작업의 라벨은 유지됩니다.");
        let actions = row()
            .gap(10.)
            .child(subtle(
                "pool-github-budget",
                visual::OPEN,
                s.tr("GitHub budget guide", "GitHub 예산 안내"),
                t,
                |_, tx| {
                    let _ = tx.open_url_redacted(
                        "https://docs.github.com/en/billing/how-tos/set-up-budgets",
                    );
                },
            ))
            .child(subtle(
                "pool-blacksmith-limit",
                visual::OPEN,
                s.tr("Blacksmith limits", "Blacksmith 지출 한도"),
                t,
                |_, tx| {
                    let _ = tx.open_url_redacted("https://app.blacksmith.sh/settings/spend-limits");
                },
            ))
            .child(subtle(
                "pool-blacksmith-cli",
                visual::OPEN,
                s.tr("Install Blacksmith CLI", "Blacksmith CLI 설치"),
                t,
                |_, tx| {
                    let _ =
                        tx.open_url_redacted("https://docs.blacksmith.sh/blacksmith-cli/overview");
                },
            ));
        page = page.child(
            panel(t)
                .child(visual::hint(t, visual::SHIELD, explanation))
                .child(actions),
        );
        let enabled = snap.config.router.pool_standby;
        let status = if enabled {
            s.tr("Stop signal", "신호 끄기")
        } else {
            s.tr("Enable signal", "신호 켜기")
        };
        let hint = if enabled {
            s.tr("The Mac publishes MINIRUNNER_MAC. Only a configured Worker can switch new jobs after a shutdown. A manual pause suspends standby.",
            "MINIRUNNER_MAC을 게시합니다. 별도 배포한 Worker가 종료 후 새 작업만 전환합니다. 일시정지하면 전환도 멈춥니다.")
        } else if snap.config.github.device_public {
            s.tr("Ask the App publisher whether a standby Worker is set up for these repositories. The signal alone cannot switch jobs. Never share an App private key.",
                "배포자에게 이 저장소용 Worker가 준비됐는지 먼저 확인하세요. 신호만 켜면 전환되지 않습니다. 앱 개인 키는 공유하지 마세요.")
        } else {
            s.tr("To switch new jobs when this Mac is offline, deploy the Cloudflare Worker separately, then enable the signal.",
            "Mac이 꺼졌을 때도 새 작업을 전환하려면 Cloudflare Worker를 별도로 배포한 뒤 신호를 켜세요.")
        };
        page = page.child(
            panel(t)
                .child(
                    row()
                        .gap(10.)
                        .center_y()
                        .child(icon(visual::GLOBE, 18., t.indicator))
                        .child(heading(t, s.tr("Offline standby", "오프라인 전환")))
                        .child(row().grow(1.))
                        .child(button("standby-toggle", status, t, toggle_standby)),
                )
                .child(caption(t, hint)),
        );
    } else {
        page = page.child(visual::hint(t,visual::SHIELD,s.tr("A verified organization App is needed to check hosted limits. All eligible self-hosted runners can take these jobs.",
            "호스팅 한도는 인증한 조직 앱에서만 확인할 수 있습니다. 같은 라벨이 있는 다른 자체 호스팅 러너도 작업을 받을 수 있습니다.")));
    }
    if snap.workers.is_empty() {
        page = page.child(row().child(subtle(
            "pool-edit",
            visual::TOOLS,
            s.tr("Change mode", "배정 방식 변경"),
            t,
            |u, _| open_setup(u, Some(false)),
        )));
    }
    page
}
