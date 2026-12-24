use super::*;
use minirunner_core::config::CacheConfig;
use minirunner_host::cleanup::{project_name, runner_name, LastCleanup};

#[derive(Default)]
pub(super) struct Controls {
    pub last: Option<LastCleanup>,
    editor: Option<Editor>,
}

struct Editor {
    base: CacheConfig,
    draft: CacheConfig,
    threshold: TextEdit,
    source: TextEdit,
}

fn save(ui: &mut Ui, base: CacheConfig, next: CacheConfig) {
    match ui.host.save_cleanup(&base, next.clone()) {
        Ok(()) => {
            ui.cache.editor = None;
            ui.notice.clear();
            if let Some(snapshot) = &mut ui.snapshot {
                snapshot.config.cache = next;
            }
        }
        Err(e) => ui.notice = e,
    }
}

fn toggle(ui: &mut Ui, _: &mut Tx) {
    let Some(snapshot) = &ui.snapshot else { return };
    let base = snapshot.config.cache.clone();
    let next = CacheConfig {
        auto_cleanup: !base.auto_cleanup,
        ..base.clone()
    };
    save(ui, base, next);
}

pub(super) fn open_settings(ui: &mut Ui) {
    let Some(snapshot) = &ui.snapshot else { return };
    let base = snapshot.config.cache.clone();
    ui.notice.clear();
    ui.cache.editor = Some(Editor {
        threshold: TextEdit::new(base.disk_free_watermark_gb.to_string()),
        source: TextEdit::new(""),
        draft: base.clone(),
        base,
    });
}

fn edit(ui: &mut Ui, _: &mut Tx) {
    open_settings(ui);
}

fn commit(ui: &mut Ui, _: &mut Tx) {
    let Some(editor) = &ui.cache.editor else {
        return;
    };
    let mut next = editor.draft.clone();
    let Some(threshold) = editor
        .threshold
        .text
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| *n > next.disk_hard_floor_gb && *n <= 200)
    else {
        ui.notice = if ui.korean {
            format!(
                "{}~200 GiB 사이의 정수를 입력하세요.",
                next.disk_hard_floor_gb + 1
            )
        } else {
            format!(
                "Enter a whole number from {} to 200 GiB.",
                next.disk_hard_floor_gb + 1
            )
        };
        return;
    };
    next.disk_free_watermark_gb = threshold;
    let value = editor.source.text.trim();
    if !value.is_empty() {
        let (items, name) = if value.contains('/') {
            if let Ok(path) = project_name(value, true) {
                (&mut next.cleanup_projects, path)
            } else if let Ok(path) = runner_name(value, true) {
                (&mut next.cleanup_runners, path)
            } else {
                ui.notice = ui
                    .tr(
                        "Choose a Rust, Flutter or Next.js project or a registered runner folder.",
                        "Rust, Flutter, Next.js 프로젝트 또는 등록된 러너 폴더를 선택하세요.",
                    )
                    .into();
                return;
            }
        } else {
            (&mut next.cleanup_ci, value.to_owned())
        };
        if !items.contains(&name) {
            items.push(name);
        }
    }
    if minirunner_core::cache::pressure::validate_sources(&next).is_err() {
        ui.notice = ui
            .tr(
                "Use a project path like ~/dev/app or a cache name like app-ci.",
                "프로젝트 경로(~/dev/app) 또는 CI 캐시 이름(app-ci)을 입력하세요.",
            )
            .into();
        return;
    }
    save(ui, editor.base.clone(), next);
}

fn settings(s: &Ui, editor: &Editor, t: tok::Theme) -> El {
    let mut body = panel(t)
        .key("cleanup-settings")
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(heading(t, s.tr("Free space target", "여유 공간 기준")).grow(1.))
                .child(
                    field("cache-threshold", &editor.threshold, t, |u| {
                        &mut u.cache.editor.as_mut().unwrap().threshold
                    })
                    .w(88.),
                )
                .child(caption(t, "GiB")),
        )
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(
                    caption(
                        t,
                        s.tr(
                            "Xcode indexes and intermediate files",
                            "Xcode 색인과 중간 빌드 파일",
                        ),
                    )
                    .grow(1.),
                )
                .child(button(
                    "cache-xcode",
                    if editor.draft.cleanup_xcode {
                        s.tr("On", "켜짐")
                    } else {
                        s.tr("Off", "꺼짐")
                    },
                    t,
                    |u, _| {
                        if let Some(edit) = &mut u.cache.editor {
                            edit.draft.cleanup_xcode = !edit.draft.cleanup_xcode;
                        }
                    },
                )),
        )
        .child(visual::rule(t));
    for name in editor
        .draft
        .cleanup_projects
        .iter()
        .chain(&editor.draft.cleanup_ci)
        .chain(&editor.draft.cleanup_runners)
    {
        let item = name.clone();
        body = body.child(
            row()
                .key(format!("source-{name}"))
                .center_y()
                .gap(12.)
                .child(
                    text(source_path(s, &editor.draft, name))
                        .font(type_::LABEL)
                        .color(t.text)
                        .min_w(0.)
                        .grow(1.)
                        .truncate(),
                )
                .child(button(
                    format!("remove-{name}"),
                    s.tr("Remove", "목록에서 제외"),
                    t,
                    move |u, _| {
                        if let Some(editor) = &mut u.cache.editor {
                            editor.draft.cleanup_projects.retain(|v| v != &item);
                            editor.draft.cleanup_ci.retain(|v| v != &item);
                            editor.draft.cleanup_runners.retain(|v| v != &item);
                        }
                    },
                )),
        );
    }
    body.child(caption(t, s.tr(
        "Add a Rust, Flutter or Next.js project, a runner folder (~/actions-runner) or a CI cache name (app-ci).",
        "Rust·Flutter·Next.js 프로젝트, 러너 폴더(~/actions-runner) 또는 CI 캐시 이름(app-ci)을 추가하세요.")))
        .child(field("cache-source", &editor.source, t, |u| &mut u.cache.editor.as_mut().unwrap().source))
        .child(visual::hint(t, visual::SHIELD, s.tr(
            "Build caches qualify after 24 hours. In enrolled runners, only .next and pnpm dependencies qualify after 7 days.",
            "빌드 캐시는 24시간 후, 등록한 러너는 7일 지난 .next와 pnpm 의존성만 정리합니다.")))
        .child(row().center_y().gap(10.)
            .child(button("cache-cancel", s.tr("Cancel", "취소"), t, |u, _| {
                u.cache.editor = None;
                u.notice.clear();
            }))
            .child(primary("finish", s.tr("Save", "저장"), commit)))
}

fn source_path(s: &Ui, cache: &CacheConfig, name: &str) -> String {
    if cache.cleanup_runners.iter().any(|item| item == name) {
        format!("{}  ·  {name}", s.tr("Runner", "러너"))
    } else if name.starts_with("~/") {
        name.to_owned()
    } else {
        format!("~/Library/Caches/{name}")
    }
}

pub(super) fn view(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    if let Some(edit) = &s.cache.editor {
        return settings(s, edit, t);
    }
    let c = &snap.config.cache;
    let enabled = c.auto_cleanup;
    let free = if snap.disk_total_gb > 0. {
        format!("{:.1} GiB", snap.disk_free_gb)
    } else {
        "—".into()
    };
    let mut body = col().key("cleanup-summary").gap(14.).child(
        row()
            .gap(12.)
            .child(metric(s.tr("Free space", "남은 공간"), free, t))
            .child(metric(
                s.tr("MiniRunner cache", "MiniRunner 캐시"),
                format!("{:.1} GiB", snap.cache.total_bytes as f64 / 1073741824.),
                t,
            ))
            .child(metric(
                s.tr("Free space target", "여유 공간 기준"),
                format!("{} GiB", c.disk_free_watermark_gb),
                t,
            )),
    );
    let mut policy = panel(t).child(
        row()
            .gap(10.)
            .center_y()
            .child(icon(visual::DISK, 19., t.indicator))
            .child(heading(t, s.tr("Automatic cleanup", "자동 정리")))
            .child(if enabled {
                visual::status(s.tr("On", "켜짐"), visual::good(t))
            } else {
                visual::status(s.tr("Off", "꺼짐"), t.text_secondary)
            })
            .child(row().grow(1.))
            .child(subtle(
                "cache-edit",
                visual::TOOLS,
                s.tr("Settings", "설정"),
                t,
                edit,
            ))
            .child(button(
                "cache-toggle",
                if enabled {
                    s.tr("Turn off", "끄기")
                } else {
                    s.tr("Turn on", "켜기")
                },
                t,
                toggle,
            )),
    );
    let rule = if !enabled {
        s.tr(
            "Automatic cache cleanup is off. The low disk safety limit still applies.",
            "자동 정리를 껐습니다. 디스크 공간이 부족하면 새 작업은 계속 제한됩니다.",
        )
        .to_owned()
    } else if s.korean {
        format!("캐시 한도는 {}일, {} GiB입니다. 여유 공간이 {} GiB 미만이면 오래된 캐시부터 정리합니다.", c.max_age_days, c.max_total_gb, c.disk_free_watermark_gb)
    } else {
        format!("Keep MiniRunner caches for up to {} days or {} GiB. Below {} GiB free, remove the oldest unused caches first.", c.max_age_days, c.max_total_gb, c.disk_free_watermark_gb)
    };
    policy = policy.child(caption(t, &rule));
    if let Some(last) = s.cache.last {
        let minutes = activity::now(s, snap).saturating_sub(last.at_unix) / 60;
        let age = match minutes {
            0 => s.tr("just now", "방금").into(),
            1..=59 if s.korean => format!("{minutes}분 전"),
            1..=59 => format!("{minutes} min ago"),
            60..=1439 if s.korean => format!("{}시간 전", minutes / 60),
            60..=1439 => format!("{} h ago", minutes / 60),
            _ if s.korean => format!("{}일 전", minutes / 1440),
            _ => format!("{} d ago", minutes / 1440),
        };
        let gb = last.recovered_bytes as f64 / 1073741824.;
        let summary = if s.korean {
            format!(
                "최근 정리  ·  {age}  ·  {}개 항목  ·  여유 공간 {gb:.2} GiB 증가",
                last.count
            )
        } else {
            format!(
                "Last cleanup  ·  {age}  ·  {} entries  ·  {gb:.2} GiB more free",
                last.count
            )
        };
        policy = policy.child(visual::hint(t, visual::CHECK, &summary));
    }
    let mut sources = panel(t).child(heading(t, s.tr("Additional folders", "추가로 관리할 폴더")));
    if !c.has_local_sources() {
        sources = sources.child(caption(t, s.tr(
            "Only MiniRunner caches are managed. Add a project or CI cache in Settings.",
            "현재 MiniRunner 캐시만 관리합니다. 설정에서 프로젝트나 CI 캐시를 추가할 수 있습니다.")));
    } else {
        if c.cleanup_xcode {
            sources = sources.child(caption(
                t,
                s.tr(
                    "Xcode indexes and intermediate files",
                    "Xcode 색인과 중간 빌드 파일",
                ),
            ));
        }
        for name in c
            .cleanup_projects
            .iter()
            .chain(&c.cleanup_ci)
            .chain(&c.cleanup_runners)
        {
            sources = sources.child(
                row()
                    .center_y()
                    .gap(9.)
                    .child(icon(
                        if name.starts_with("~/") {
                            visual::CODE
                        } else {
                            visual::CACHE
                        },
                        16.,
                        t.text_secondary,
                    ))
                    .child(
                        text(source_path(s, c, name))
                            .font(type_::LABEL)
                            .color(t.text)
                            .min_w(0.)
                            .grow(1.)
                            .truncate(),
                    ),
            );
        }
        sources = sources.child(visual::rule(t))
            .child(visual::hint(t, visual::SHIELD, s.tr(
                "Build caches qualify after 24 hours, runner caches after 7 days. Active builds and releases are protected.",
                "빌드 캐시는 24시간, 러너 캐시는 7일 후 정리합니다. 진행 중인 작업과 배포 파일은 보호합니다.")));
    }
    body = body.child(policy).child(sources);
    for entry in snap.cache.entries.iter().take(6) {
        body = body.child(line(
            &entry.kind,
            &format!(
                "{:.1} MiB   ·   {}",
                entry.size_bytes as f64 / 1048576.,
                if entry.locked {
                    s.tr("In use", "사용 중")
                } else {
                    s.tr("Available", "사용 가능")
                }
            ),
            t,
        ));
    }
    body
}
