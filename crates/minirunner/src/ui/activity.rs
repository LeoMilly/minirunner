//! Dashboard. A missing sample stays unknown, even while a supervisor starts.
use super::*;
use minirunner_core::{engine::HistoryPoint, timeutil::now_unix};
use rune::{canvas, Color, Shape, ShapeGradient};

pub(super) fn now(_s: &Ui, _snapshot: &Snapshot) -> u64 {
    #[cfg(debug_assertions)]
    if _s.preview_dark.is_some() {
        return _snapshot.now_unix;
    }
    now_unix()
}

pub(super) fn state(s: &Ui, snap: &Snapshot) -> (&'static str, bool) {
    let reason = if !s.supervisor_running {
        s.tr("Stopped", "중지됨")
    } else if snap.draining {
        s.tr("Finishing jobs", "작업 후 종료")
    } else if snap.manual_pause {
        s.tr("Paused", "일시정지됨")
    } else if snap.docker_unavailable {
        s.tr("Retrying Docker", "Docker 재연결 중")
    } else if snap.last_error.is_some() {
        s.tr("Needs attention", "확인 필요")
    } else if snap.now_unix == 0 {
        s.tr("Connecting…", "연결 중…")
    } else if snap.paused {
        match snap.pause_reason.as_deref() {
            Some("cpu") => s.tr("High CPU usage", "CPU 부하 높음"),
            Some("memory") => s.tr("Low memory", "메모리 부족"),
            Some("disk_floor") => s.tr("Low disk space", "디스크 공간 부족"),
            _ => s.tr("Paused", "일시정지됨"),
        }
    } else {
        return (s.tr("Monitoring", "모니터링 중"), true);
    };
    (reason, false)
}

pub(super) fn header(s: &Ui, snap: &Snapshot, t: tok::Theme, title: &str) -> El {
    let (label, ok) = state(s, snap);
    let mut header = row()
        .center_y()
        .gap(16.)
        .child(
            text(title)
                .font(TextStyle::new(26., 670.))
                .color(t.text)
                .grow(1.),
        )
        .child(visual::status(
            label,
            if ok {
                visual::good(t)
            } else {
                visual::warning(t)
            },
        ));
    if !s.supervisor_running {
        header = header.child(primary("start-service", s.tr("Start", "시작"), |u, _| {
            u.notice.clear();
            if let Err(error) = start_daemon() {
                u.notice = error.to_string();
            }
        }));
    } else if !snap.draining {
        let label = if snap.manual_pause {
            s.tr("Resume", "다시 시작")
        } else {
            s.tr("Pause", "일시정지")
        };
        header = header.child(
            row()
                .key("pause")
                .role("button")
                .label(label)
                .focusable(true)
                .center()
                .h(33.)
                .gap(7.)
                .px(12.)
                .radius(9.)
                .fill(t.card)
                .border(1., t.card_border)
                .hover(t.hover)
                .press(t.press)
                .on_press(|u: &mut Ui, _: &mut Tx| match u.host.toggle_pause() {
                    Ok(snapshot) => {
                        u.snapshot = Some(snapshot);
                        u.notice.clear();
                    }
                    Err(err) => u.notice = err,
                })
                .child(icon(
                    if snap.manual_pause {
                        visual::PLAY
                    } else {
                        visual::PAUSE
                    },
                    16.,
                    t.text,
                ))
                .child(text(label).font(TextStyle::new(13., 540.)).color(t.text)),
        );
    }
    header
}

pub(super) fn signal(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let latest = snap.sync_history.last();
    let (label, ok) = match latest {
        Some(record) if !record.ok => (
            s.tr(
                "Could not update GitHub. Check Variables write access.",
                "GitHub에 게시하지 못했습니다. Variables 쓰기 권한을 확인하세요.",
            )
            .to_owned(),
            false,
        ),
        Some(record) => {
            let age = now(s, snap).saturating_sub(record.at_unix);
            let slots = record.free_slots;
            if age > 90 {
                (
                    s.tr(
                        "Signal expired. New Auto jobs use GitHub.",
                        "슬롯 정보가 만료되었습니다. 새 자동 배정 작업은 GitHub에서 실행됩니다.",
                    )
                    .to_owned(),
                    false,
                )
            } else if s.korean {
                (
                    format!("GitHub에 여유 슬롯 {slots}개 게시  ·  {age}초 전"),
                    true,
                )
            } else {
                (
                    format!(
                        "{slots} free {} shared with GitHub  ·  {age}s ago",
                        if slots == 1 { "slot" } else { "slots" }
                    ),
                    true,
                )
            }
        }
        None => (
            s.tr(
                "Waiting for the first capacity update on GitHub…",
                "GitHub에 첫 슬롯 정보를 게시하는 중…",
            )
            .to_owned(),
            false,
        ),
    };
    row()
        .center_y()
        .gap(7.)
        .child(icon(
            visual::ROUTE,
            15.,
            if ok {
                visual::good(t)
            } else {
                visual::warning(t)
            },
        ))
        .child(
            text(label)
                .font(TextStyle::new(12.5, 480.))
                .color(if ok {
                    t.text_secondary
                } else {
                    visual::warning(t)
                })
                .min_w(0.)
                .grow(1.)
                .wrap(),
        )
}

fn capacity(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let mode = if snap.config.router.free_pool.is_some() {
        s.tr("Free pool", "무료 러너 풀")
    } else if snap.config.router.github_auto {
        s.tr("GitHub Auto", "GitHub 자동 배정")
    } else if snap.config.router.enabled {
        s.tr("Hybrid", "하이브리드")
    } else {
        s.tr("This Mac only", "이 Mac만")
    };
    let environment = if !snap.config.runners.os_mode.uses_linux() {
        "macOS"
    } else {
        snap.config.runners.linux_runtime.display_name()
    };
    let metric = |label: &str, n: Option<u32>, max: Option<u32>| {
        let mut value = row().center_y().gap(6.).child(
            text(n.map_or_else(|| "—".into(), |n| n.to_string()))
                .font(TextStyle::new(32., 640.))
                .color(t.text),
        );
        if let Some(limit) = max {
            value = value.child(
                text(format!("/ {limit}"))
                    .font(TextStyle::new(18., 500.))
                    .color(t.text_secondary)
                    .mt(9.),
            );
        }
        col()
            .grow(1.)
            .flex_basis(0.)
            .gap(4.)
            .child(
                text(label)
                    .font(TextStyle::new(13., 480.))
                    .color(t.text_secondary),
            )
            .child(value)
    };
    let current = s.supervisor_running && snap.now_unix != 0;
    let mut info = col()
        .grow(1.)
        .min_w(0.)
        .gap(18.)
        .child(
            row()
                .gap(9.)
                .center_y()
                .child(icon(visual::MAC, 19., t.indicator))
                .child(
                    text(environment)
                        .font(TextStyle::new(14., 590.))
                        .color(t.text),
                )
                .child(text(" / ").font(type_::BODY).color(t.text_secondary))
                .child(
                    text(mode)
                        .font(TextStyle::new(14., 570.))
                        .color(t.indicator),
                ),
        )
        .child(
            row()
                .gap(8.)
                .child(metric(
                    s.tr("Running", "실행 중"),
                    current.then_some(snap.active_slots),
                    Some(snap.max_concurrent),
                ))
                .child(metric(
                    s.tr("Available", "여유 슬롯"),
                    current.then_some(snap.free_slots),
                    None,
                ))
                .child(metric(
                    s.tr("Queued", "대기 중"),
                    snap.local_queued.map(|n| n as u32),
                    None,
                )),
        );
    if snap.config.router.free_pool.is_some() {
        info = info.child(free_pool::signal(s, snap, t));
    } else if snap.config.router.github_auto {
        info = info.child(signal(s, snap, t));
    } else {
        let limit = snap.concurrency_cap;
        let idle = snap.idle_slots;
        let line = if s.korean {
            format!("현재 동시 실행 한도 {limit}개  ·  유휴 러너 {idle}개")
        } else {
            format!("Current limit {limit}  ·  {idle} idle runners")
        };
        info = info.child(caption(t, if current { &line } else { state(s, snap).0 }));
    }
    row()
        .center_y()
        .pl(24.)
        .pr(12.)
        .gap(10.)
        .py(13.)
        .gradient(ink(t, 0x1d263d, 0xf0f5ff), ink(t, 0x191f30, 0xe9efff))
        .border(1., ink(t, 0x303f63, 0xd5dff7))
        .radius(16.)
        .child(info)
        .child(visual::stack(t, 202., state(s, snap).1))
}

fn resource(
    t: tok::Theme,
    snap: &Snapshot,
    mark: &str,
    label: &str,
    value: String,
    c: Color,
    read: impl Fn(&HistoryPoint) -> f32,
) -> El {
    let history = &snap.history[snap.history.len().saturating_sub(48)..];
    let mut graph = Shape::new();
    let w = 170.;
    let h = 38.;
    if history.len() > 1 {
        let mut points: Vec<_> = history
            .iter()
            .enumerate()
            .map(|(i, p)| {
                [
                    w * i as f32 / (history.len() - 1) as f32,
                    h - 2. - (h - 4.) * read(p).clamp(0., 1.),
                ]
            })
            .collect();
        let trace = points.clone();
        points.extend([[w, h], [0., h]]);
        graph = graph
            .fill_gradient(
                points,
                ShapeGradient::vertical(c.alpha(0.24), c.alpha(0.01)),
            )
            .stroke(trace, 1.8, c);
    } else if let Some(latest) = history.last() {
        graph = graph
            .rounded_rect([0., h - 6., w, 5.], 2., t.control_track)
            .rounded_rect([0., h - 6., w * read(latest).clamp(0., 1.), 5.], 2., c);
    }
    col()
        .grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .gap(7.)
        .px(16.)
        .py(14.)
        .fill(t.card)
        .border(1., t.card_border)
        .radius(13.)
        .child(
            row().center_y().gap(7.).child(icon(mark, 16., c)).child(
                text(label)
                    .font(TextStyle::new(12.5, 500.))
                    .color(t.text_secondary),
            ),
        )
        .child(
            text(if history.is_empty() {
                "—".into()
            } else {
                value
            })
            .font(TextStyle::new(22., 620.))
            .color(t.text),
        )
        .child(canvas(graph.view_box(w, h)).w_full().h(h).a11y_hidden())
}

fn resources(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    row()
        .gap(12.)
        .child(resource(
            t,
            snap,
            visual::CPU,
            "CPU",
            format!("{:.0}%", snap.cpu_percent),
            t.indicator,
            |p| p.cpu_percent / 100.,
        ))
        .child(resource(
            t,
            snap,
            visual::RAM,
            s.tr("Memory", "메모리"),
            format!("{:.0}%", snap.mem_used_percent),
            ink(t, 0xbaa0ff, 0x8453d3),
            |p| p.mem_used_percent / 100.,
        ))
        .child(resource(
            t,
            snap,
            visual::DISK,
            s.tr("Disk free", "디스크 여유"),
            format!("{:.1} GB", snap.disk_free_gb),
            visual::good(t),
            |p| (p.disk_free_gb / snap.disk_total_gb.max(1.)) as f32,
        ))
}

pub(super) fn jobs(s: &Ui, snap: &Snapshot, t: tok::Theme, all: bool) -> El {
    let mut content = col().gap(10.);
    if !all {
        content = content.child(
            row()
                .center_y()
                .child(heading(t, s.tr("Runner activity", "러너 활동")).grow(1.))
                .child(subtle(
                    "see-runners",
                    visual::RUNNER,
                    s.tr("All runners", "전체 러너"),
                    t,
                    |u, _| u.navigate(Tab::Workers),
                )),
        );
    }
    if snap.workers.is_empty() {
        let message = if snap.local_queued.is_some_and(|n| n > 0) {
            s.tr(
                "Jobs are queued. MiniRunner starts a runner when capacity is available.",
                "대기 중인 작업이 있습니다. 여유 슬롯이 생기면 러너가 시작됩니다.",
            )
        } else if snap.manual_pause {
            s.tr(
                "Resume to accept jobs on this Mac.",
                "이 Mac에서 작업을 받으려면 다시 시작하세요.",
            )
        } else {
            s.tr(
                "No active jobs. Run a check from your private repository.",
                "현재 실행 중인 작업이 없습니다. 비공개 저장소에서 테스트를 실행해 보세요.",
            )
        };
        return content.child(
            panel(t).child(
                row()
                    .center_y()
                    .gap(14.)
                    .child(icon(visual::RUNNER, 24., t.text_secondary))
                    .child(caption(t, message).grow(1.).min_w(0.).flex_basis(0.))
                    .child(button(
                        "test",
                        s.tr("Open workflow", "워크플로 열기"),
                        t,
                        |u, _| workflow::select(u, 0),
                    )),
            ),
        );
    }
    let mut list = panel(t);
    for (i, w) in snap
        .workers
        .iter()
        .take(if all { usize::MAX } else { 2 })
        .enumerate()
    {
        let (state, c) = match w.status.as_str() {
            "busy" => (s.tr("Running", "실행 중"), visual::good(t)),
            "pending" => (s.tr("Starting", "준비 중"), t.indicator),
            "draining" => (s.tr("Draining", "작업 후 종료"), visual::warning(t)),
            "idle" => (s.tr("Idle", "유휴"), t.text_secondary),
            _ => (s.tr("Stopped", "종료"), t.text_secondary),
        };
        if i > 0 {
            list = list.child(visual::rule(t));
        }
        let mut task = col()
            .grow(1.)
            .min_w(0.)
            .gap(4.)
            .child(
                text(w.job_name.as_deref().unwrap_or(&w.id))
                    .font(TextStyle::new(14., 590.))
                    .color(t.text)
                    .truncate(),
            )
            .child(
                text(if w.repository.is_empty() {
                    &w.os
                } else {
                    &w.repository
                })
                .font(type_::LABEL)
                .color(t.text_secondary)
                .truncate(),
            );
        if all && w.job_name.is_some() {
            task = task.child(caption(t, &w.id));
        }
        let duration = format!("{}:{:02}", w.elapsed_sec / 60, w.elapsed_sec % 60);
        let mut item = row()
            .center_y()
            .gap(16.)
            .child(
                row()
                    .size(36., 36.)
                    .center()
                    .fill(c.alpha(0.10))
                    .radius(10.)
                    .child(icon(visual::CODE, 20., c)),
            )
            .child(task)
            .child(visual::status(state, c))
            .child(
                text(duration)
                    .font(TextStyle::new(13., 490.).mono())
                    .color(t.text_secondary),
            );
        if let Some(url) = minirunner_core::workflow::actions_url(&w.repository) {
            item = item.child(subtle(
                format!("actions-{i}"),
                visual::OPEN,
                "Actions",
                t,
                move |_, tx| {
                    let _ = tx.open_url_redacted(&url);
                },
            ));
        }
        list = list.child(item);
    }
    content.child(list)
}

pub(super) fn overview(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let mut page = col()
        .gap(18.)
        .child(capacity(s, snap, t))
        .child(jobs(s, snap, t, false))
        .child(
            col()
                .gap(12.)
                .child(heading(t, s.tr("Mac resources", "Mac 리소스")))
                .child(resources(s, snap, t)),
        );
    if snap.config.router.enabled {
        page = page.child(routing::providers(s, snap, t));
    } else {
        let fixed = minirunner_core::fixed::repositories(&snap.config.github);
        let count = snap
            .config
            .github
            .repositories
            .len()
            .max(fixed.len())
            .max(1);
        let repos = if count == 1 {
            fixed
                .first()
                .map(|(r, _)| (*r).to_owned())
                .unwrap_or_else(|| snap.config.github.target.clone())
        } else if s.korean {
            format!("연결된 저장소 {count}개")
        } else {
            format!("{count} connected repositories")
        };
        page = page.child(
            panel(t).child(
                row()
                    .center_y()
                    .gap(12.)
                    .child(icon(visual::REPO, 19., t.indicator))
                    .child(
                        col()
                            .gap(4.)
                            .grow(1.)
                            .min_w(0.)
                            .child(
                                text(repos)
                                    .font(TextStyle::new(14., 570.))
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(if snap.config.is_fixed() {
                                    format!(
                                        "{} · self-hosted",
                                        modes::count_label(s, snap.config.runners.max_concurrent)
                                    )
                                } else if snap.config.router.free_pool.is_some() {
                                    "self-hosted".into()
                                } else {
                                    snap.config.local_label()
                                })
                                .font(TextStyle::new(12., 480.).mono())
                                .color(t.text_secondary)
                                .truncate(),
                            ),
                    )
                    .child(subtle(
                        "workflow",
                        visual::FLOW,
                        s.tr("Set up workflow", "워크플로 설정"),
                        t,
                        |u, _| workflow::select(u, 0),
                    )),
            ),
        );
    }
    page
}

pub(super) fn repositories(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    if snap.config.is_fixed() {
        return modes::repositories(s, snap, t);
    }
    let count = snap.repositories.len();
    let total: u64 = snap.repositories.iter().map(|r| r.completed).sum();
    let minutes: u64 = snap.repositories.iter().map(|r| r.minutes).sum();
    let mut page = col().gap(16.);
    if count > 0 {
        page = page.child(
            row()
                .gap(10.)
                .child(metric(
                    s.tr("Connected", "연결된 저장소"),
                    count.to_string(),
                    t,
                ))
                .child(metric(
                    s.tr("Local jobs ended", "로컬 종료 작업"),
                    total.to_string(),
                    t,
                ))
                .child(metric(
                    s.tr("Compute minutes", "로컬 실행 시간(분)"),
                    minutes.to_string(),
                    t,
                )),
        );
        let mut list = panel(t).gap(12.);
        let start = (s.page * 5).min((count - 1) / 5 * 5);
        for (i, repo) in snap.repositories.iter().enumerate().skip(start).take(5) {
            if i > start {
                list = list.child(visual::rule(t));
            }
            let queue = repo
                .sampled_at
                .filter(|&at| now(s, snap).saturating_sub(at) <= 60)
                .map_or_else(|| "—".to_owned(), |_| repo.queued.to_string());
            let detail = if s.korean {
                format!(
                    "대기 {queue}   ·   종료 {}   ·   ${:.3}",
                    repo.completed,
                    repo.minutes as f64 * 0.006
                )
            } else {
                format!(
                    "{queue} queued   ·   {} ended   ·   ${:.3}",
                    repo.completed,
                    repo.minutes as f64 * 0.006
                )
            };
            let running = if repo.running == 0 {
                s.tr("Idle", "대기").to_owned()
            } else if s.korean {
                format!("실행 중 {}", repo.running)
            } else {
                format!("{} running", repo.running)
            };
            list = list.child(
                row()
                    .center_y()
                    .gap(14.)
                    .child(
                        row()
                            .size(36., 36.)
                            .center()
                            .radius(9.)
                            .fill(t.indicator.alpha(0.11))
                            .child(icon(visual::REPO, 19., t.indicator)),
                    )
                    .child(
                        col()
                            .gap(5.)
                            .grow(1.)
                            .min_w(0.)
                            .child(
                                text(repo.name.clone())
                                    .font(TextStyle::new(14., 570.))
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(
                                text(detail)
                                    .font(TextStyle::new(12., 440.))
                                    .color(t.text_secondary)
                                    .truncate(),
                            ),
                    )
                    .child(visual::status(
                        &running,
                        if repo.running > 0 {
                            visual::good(t)
                        } else {
                            t.text_secondary
                        },
                    ))
                    .child(subtle(
                        format!("setup-{i}"),
                        visual::RIGHT,
                        s.tr("Workflow", "워크플로"),
                        t,
                        move |u, _| {
                            workflow::select(u, i);
                        },
                    )),
            );
        }
        page=page.child(list).child(caption(t,s.tr(
            "Dollar values estimate Linux compute at $0.006 per minute. A dash means the queue sample is unavailable.",
            "금액은 Linux 분당 $0.006을 기준으로 환산한 값입니다. 최신 대기 수를 확인할 수 없으면 —로 표시합니다.")));
        if count > 5 {
            let mut controls = row().gap(8.).center_y();
            if start > 0 {
                controls = controls.child(button(
                    "prev",
                    s.tr("Previous", "이전"),
                    t,
                    move |u, _| u.page = start / 5 - 1,
                ));
            }
            controls = controls.child(caption(
                t,
                &format!("{} / {}", start / 5 + 1, count.div_ceil(5)),
            ));
            if start + 5 < count {
                controls =
                    controls.child(button("more", s.tr("Next", "다음"), t, move |u, _| {
                        u.page = start / 5 + 1
                    }));
            }
            page = page.child(controls);
        }
    } else {
        page = page.child(
            panel(t)
                .child(heading(t, &snap.config.github.target))
                .child(caption(
                t,
                s.tr(
                    "Single target. Choose private repositories in setup to share capacity.",
                    "단일 대상입니다. 설정에서 비공개 저장소를 선택하면 여유 슬롯을 공유합니다.",
                ),
            )),
        );
    }
    if snap.workers.is_empty() {
        page.child(row().child(primary(
            "configure",
            s.tr("Mode & repositories", "운영 방식 및 저장소 변경"),
            |u, _| open_setup(u, None),
        )))
    } else {
        page.child(visual::hint(
            t,
            visual::PAUSE,
            s.tr(
                "Pause and wait for runners to exit before changing modes or repositories.",
                "운영 방식이나 저장소를 변경하려면 일시정지한 뒤 러너가 모두 종료될 때까지 기다리세요.",
            ),
        ))
    }
}
