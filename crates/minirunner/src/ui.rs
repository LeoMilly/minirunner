use std::sync::{Arc, Mutex};

use minirunner_core::config::{Config, LinuxRuntime, Scope};
use minirunner_core::connect::EnvironmentReport;
use minirunner_core::engine::Snapshot;
use minirunner_core::secrets::ACCOUNT_PAT;
use minirunner_host::{collect_environment, env::HelperStatus, Host};
mod containers;
mod github_setup;
mod install;
mod prerequisites;
mod routing;
use rune::tok::{self, radius, space, type_};
use rune::{
    col, row, text, text_input, App, AppHandle, Cx, El, TextEdit, TextStyle, Tray, TrayEvent,
    TrayIcon, TrayItem, TraySpec, Tx,
};

struct Ui {
    host: std::sync::LazyLock<Arc<Host>>,
    snapshot: Option<Snapshot>,
    environment: Option<EnvironmentReport>,
    tab: Tab,
    wizard: bool,
    step: u8,
    runtime: LinuxRuntime,
    github: github_setup::Setup,
    app_mode: bool,
    hybrid: bool,
    policy: minirunner_core::config::RouterConfig,
    routing: routing::Fields,
    notice: String,
    page: usize,
    target: TextEdit,
    pat: TextEdit,
    slots: TextEdit,
    memory: TextEdit,
    message: String,
    korean: bool,
    helper: HelperStatus,
    install: install::Selection,
    containers: containers::Viewer,
    busy: bool,
    handle: Option<AppHandle<Ui>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Workers,
    Containers,
    Projects,
    Cache,
    Router,
    Priority,
}

fn korean_locale() -> bool {
    std::fs::read_to_string(minirunner_core::config::default_config_path().with_file_name("locale"))
        .is_ok_and(|value| value.trim().split(['-', '_']).next() == Some("ko"))
}

fn init_placeholder() -> Ui {
    Ui {
        host: std::sync::LazyLock::new(|| {
            Host::open().unwrap_or_else(|err| {
                eprintln!("{err}");
                std::process::exit(1);
            })
        }),
        snapshot: None,
        environment: None,
        tab: Tab::Overview,
        wizard: true,
        step: 1,
        runtime: LinuxRuntime::Colima,
        github: github_setup::Setup::from_config(&Config::default()),
        app_mode: false,
        hybrid: false,
        policy: Default::default(),
        routing: routing::Fields::new(&Default::default()),
        notice: String::new(),
        page: 0,
        target: TextEdit::new(""),
        pat: TextEdit::new("").secure(),
        slots: TextEdit::new("2"),
        memory: TextEdit::new("6"),
        message: String::new(),
        korean: korean_locale(),
        helper: HelperStatus::Unknown,
        install: Default::default(),
        containers: Default::default(),
        busy: false,
        handle: None,
    }
}

pub fn run() {
    let app = App::new(rune::AppSpec::<Ui> {
        ..rune::AppSpec::new("MiniRunner", (980.0, 700.0), init_placeholder, view)
    })
    .keep_running()
    .accessory()
    .on_close(|_, _| {});

    let handle = app.handle();
    let handle_for_init = handle.clone();
    handle.update(move |ui, _| {
        ui.handle = Some(handle_for_init);
        refresh(ui);
    });

    // The CLI owns the lifetime lock. A second UI launch simply reconnects.
    if let Err(err) = start_daemon() {
        eprintln!("MiniRunner daemon: {err}");
    }

    let tray_slot: Arc<Mutex<Option<Tray>>> = Arc::new(Mutex::new(None));
    let tray_app = app.handle();
    let icon = tray_icon();
    let spec = TraySpec::new("com.minirunner.app", "MiniRunner", icon)
        .tooltip("MiniRunner")
        .menu(tray_menu(false, korean_locale()))
        .menu_on_primary_click(true);
    match Tray::new(spec, move |event| match event {
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => tray_app.open(),
            "pause" => {
                let app = tray_app.clone();
                app.update(|ui, _| {
                    if let Ok(snapshot) = ui.host.toggle_pause() {
                        ui.snapshot = Some(snapshot);
                    }
                });
            }
            "quit" => tray_app.quit(),
            _ => {}
        },
        TrayEvent::Activate { token } => {
            if let Some(token) = token {
                tray_app.activate(token);
            } else {
                tray_app.open();
            }
        }
        _ => {}
    }) {
        Ok(tray) => {
            if let Ok(mut slot) = tray_slot.lock() {
                *slot = Some(tray);
            }
        }
        Err(err) => eprintln!("tray: {err}"),
    }

    let ticker = app.handle();
    let tray_tick = tray_slot.clone();
    std::thread::spawn(move || {
        let previous = Arc::new(Mutex::new(None));
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let tray = tray_tick.clone();
            let previous = previous.clone();
            ticker.update(move |ui, _| {
                refresh(ui);
                let Some(snapshot) = &ui.snapshot else { return };
                let Ok(guard) = tray.lock() else { return };
                let Some(tray) = guard.as_ref() else { return };
                let title = if ui.korean {
                    format!(
                        "실행 {} · 유휴 {}",
                        snapshot.active_slots, snapshot.idle_slots
                    )
                } else {
                    format!(
                        "{} busy · {} idle",
                        snapshot.active_slots, snapshot.idle_slots
                    )
                };
                tray.set_title(&title);
                let menu = (snapshot.manual_pause, ui.korean);
                if let Ok(mut last) = previous.lock() {
                    if *last != Some(menu) {
                        tray.set_menu(tray_menu(menu.0, menu.1));
                        *last = Some(menu);
                    }
                }
            });
        }
    });

    app.run();
}

fn start_daemon() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut daemon = Command::new(std::env::current_exe()?)
        .arg("start")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = daemon.wait();
    });
    Ok(())
}

fn refresh(ui: &mut Ui) {
    if let Ok(snapshot) = ui.host.snapshot() {
        if ui.snapshot.is_none() {
            load_wizard(ui, &snapshot.config);
        }
        if ui.snapshot.is_none() {
            ui.wizard = !snapshot.config.onboarding_completed;
            if !snapshot.config.runners.os_mode.uses_linux() {
                ui.step = 2;
            }
        }
        ui.snapshot = Some(snapshot);
    }
    if ui.wizard && ui.step == 1 && ui.environment.is_none() && !ui.busy {
        prerequisites::check(ui, false);
    }
    if ui.tab == Tab::Containers && !ui.wizard {
        containers::load(ui, false);
    }
}

fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    let t = tok::theme(cx.system_dark());
    let body = if s.wizard {
        wizard(s, t)
    } else {
        dashboard(s, t)
    };
    col().key("root").w_full().h_full().fill(t.bg).child(body)
}

fn wizard(s: &Ui, t: tok::Theme) -> El {
    if s.step == 1 && s.containers.preview {
        return col()
            .w_full()
            .h_full()
            .px(space::S6)
            .py(space::S6)
            .child(containers::view(s, t));
    }
    if s.step == 1 && s.install.review {
        return install::view(s, t);
    }
    let mut page = col()
        .key("wizard")
        .w_full()
        .h_full()
        .px(space::S6)
        .py(space::S6)
        .gap(space::S3)
        .child(
            text(s.tr("MINIRUNNER    /    SETUP", "MINIRUNNER    /    설정"))
                .font(type_::TITLE)
                .color(tok::accent(0, true)),
        )
        .child(
            text(match s.step {
                1 => s.tr("Choose a Linux runtime", "Linux 실행 환경 선택"),
                2 => s.tr("Connect private repositories", "비공개 저장소 연결"),
                _ => s.tr("Set your worker budget", "워커 한도 설정"),
            })
            .font(TextStyle::new(27., 650.))
            .color(t.text),
        )
        .child(
            text(if s.korean {
                format!("3단계 중 {}단계", s.step)
            } else {
                format!("Step {} of 3", s.step)
            })
            .font(type_::LABEL)
            .color(t.text),
        );
    match s.step {
        1 => page = page.child(prerequisites::view(s, t)),
        2 => page = page.child(github_setup::view(s, t)),
        _ => {
            if let Some(r) = &s.github.review {
                page = page
                    .child(github_setup::summary(s, r, t))
                    .child(github_setup::final_scope(s, r, t));
            }
            page = page
                .child(text(s.tr("Maximum slots (automatic scaling)","최대 슬롯 수 (자동 조정)")).font(type_::LABEL).color(t.text))
                .child(field("slots", &s.slots, t, |ui| &mut ui.slots))
                .child(
                    text(s.tr("Memory per slot (GB)","슬롯당 메모리 (GB)"))
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(field("memory", &s.memory, t, |ui| &mut ui.memory))
                .child(
                    text(s.tr("CPU and available memory determine how many workers can run, up to this limit.","CPU와 사용 가능한 메모리에 따라 한도 내에서 실행됩니다."))
                        .font(type_::BODY)
                        .color(t.text_secondary),
                );
            if !s.app_mode || github_setup::ready(s) {
                let label = if s.app_mode {
                    s.tr(
                        "Save new Keychain entry and enable runners",
                        "새 키체인 항목 저장 및 러너 활성화",
                    )
                } else {
                    s.tr("Finish setup", "설정 완료")
                };
                page = page.child(button("finish", label, t, |ui, _| finish_setup(ui)));
            } else {
                page = page.child(
                    text(s.tr(
                        "Go back and verify again. Check for active workers or changed settings.",
                        "이전 단계에서 다시 확인하세요. 실행 중인 워커와 설정 변경을 확인하세요.",
                    ))
                    .font(type_::LABEL)
                    .color(t.text),
                );
            }
        }
    }
    if !s.message.is_empty() {
        page = page.child(
            text(s.message.clone())
                .font(type_::LABEL)
                .color(t.text)
                .wrap(),
        );
    }
    let mut actions = row().gap(space::S2);
    if s.step > 1
        && !s.busy
        && (s.step != 2 || (s.github.review.is_none() && prerequisites::uses_linux(s)))
    {
        actions = actions.child(button("back", s.tr("Back", "이전"), t, |ui, _| {
            ui.step -= 1;
            if ui.step == 1 {
                prerequisites::check(ui, false);
            }
            ui.message.clear();
        }));
    }
    if (s.step == 1 || (s.step == 2 && s.github.review.is_none()))
        && !s.busy
        && s.snapshot
            .as_ref()
            .is_some_and(|v| v.config.onboarding_completed)
    {
        actions = actions.child(button(
            "cancel-setup",
            s.tr("Cancel", "취소"),
            t,
            |ui, _| {
                ui.wizard = false;
                if let Some(snapshot) = &ui.snapshot {
                    ui.runtime = snapshot.config.runners.linux_runtime;
                }
            },
        ));
    }
    if s.step < 3
        && !s.busy
        && (s.step != 1 || prerequisites::ready(s))
        && (s.step != 2 || !s.app_mode || github_setup::ready(s))
    {
        actions = actions.child(button("next", s.tr("Next", "다음"), t, |ui, _| {
            if ui.step == 1 {
                prerequisites::check(ui, true);
                return;
            }
            if ui.app_mode && !github_setup::ready(ui) {
                return;
            }
            ui.step += 1;
            ui.message.clear();
        }));
    }
    page.child(actions)
}

fn dashboard(s: &Ui, t: tok::Theme) -> El {
    let title = match s.tab {
        Tab::Overview => s.tr("Overview", "개요"),
        Tab::Workers => s.tr("Workers", "러너"),
        Tab::Containers => s.tr("Containers", "컨테이너"),
        Tab::Projects => s.tr("Repositories", "저장소"),
        Tab::Cache => s.tr("Cache", "캐시"),
        Tab::Router => s.tr("Workflow", "워크플로"),
        Tab::Priority => s.tr("Runner priority", "러너 우선순위"),
    };
    let mut main = col()
        .grow(1.)
        .min_w(0.)
        .px(28.)
        .py(26.)
        .gap(16.)
        .child(text(title).font(TextStyle::new(27., 650.)).color(t.text));
    if let Some(snap) = &s.snapshot {
        let runtime = match snap.config.runners.linux_runtime {
            LinuxRuntime::Colima => "Colima",
            LinuxRuntime::Docker => "Docker Desktop",
        };
        main = main.child(
            text(format!(
                "{}    /    {}    /    {}",
                if snap.repositories.len() > 1 {
                    if s.korean {
                        format!("저장소 {}개", snap.repositories.len())
                    } else {
                        format!("{} repositories", snap.repositories.len())
                    }
                } else {
                    snap.config.github.target.clone()
                },
                runtime,
                if snap.paused {
                    s.tr("Paused", "일시정지됨")
                } else {
                    s.tr("Monitoring", "모니터링 중")
                }
            ))
            .font(type_::BODY)
            .color(t.text_secondary),
        );
        match s.tab {
            Tab::Overview => main = main.child(routing::overview(s, snap, t)),
            Tab::Projects => {
                main=main.child(text(s.tr("Queue samples · active jobs · local jobs ended · estimated Linux compute value at $0.006/min","대기열 표본 · 실행 중 · 로컬 종료 작업 · Linux 분당 $0.006 기준 예상 비용")).font(type_::LABEL).color(t.text_secondary).wrap());
                for repo in snap.repositories.iter().skip(s.page * 5).take(5) {
                    main = main.child(line(
                        &repo.name,
                        &if s.korean {
                            format!(
                                "대기 {}   /   실행 {}   /   종료 {}   /   ${:.3}",
                                repo.queued,
                                repo.running,
                                repo.completed,
                                repo.minutes as f64 * 0.006
                            )
                        } else {
                            format!(
                                "{} queued   /   {} active   /   {} ended   /   ${:.3}",
                                repo.queued,
                                repo.running,
                                repo.completed,
                                repo.minutes as f64 * 0.006
                            )
                        },
                        t,
                    ));
                }
                if snap.repositories.is_empty() {
                    main = main.child(
                        text(s.tr(
                            "Single-target mode. Open setup to select repositories.",
                            "단일 대상 모드입니다. 설정에서 저장소를 선택하세요.",
                        ))
                        .font(type_::BODY)
                        .color(t.text),
                    );
                }
                let mut actions = row().gap(8.);
                if s.page > 0 {
                    actions =
                        actions.child(button("prev", s.tr("Previous", "이전"), t, |u, _| {
                            u.page -= 1
                        }));
                }
                if (s.page + 1) * 5 < snap.repositories.len() {
                    actions = actions.child(button("more", s.tr("More", "다음"), t, |u, _| {
                        u.page += 1
                    }));
                }
                if snap.workers.is_empty() {
                    actions = actions.child(button(
                        "configure",
                        s.tr("Open setup", "설정 열기"),
                        t,
                        |u, _| {
                            if let Some(c) = u.snapshot.as_ref().map(|v| v.config.clone()) {
                                load_wizard(u, &c)
                            }
                            u.wizard = true;
                            u.step = if prerequisites::uses_linux(u) { 1 } else { 2 };
                            u.page = 0;
                            u.message.clear();
                            if u.step == 1 {
                                prerequisites::check(u, false);
                            }
                        },
                    ));
                } else {
                    actions = actions.child(
                        text(s.tr(
                            "Pause and drain before changing repositories.",
                            "저장소를 바꾸려면 일시정지하고 모든 작업이 끝날 때까지 기다리세요.",
                        ))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                    );
                }
                main = main.child(actions);
            }
            Tab::Containers => main = main.child(containers::view(s, t)),
            Tab::Workers => {
                if snap.workers.is_empty() {
                    main = main.child(
                        text(
                            s.tr("No workers online. In on-demand mode, workers start when jobs queue.","현재 온라인 러너가 없습니다. 주문형 모드에서는 작업이 대기열에 들어오면 러너가 시작됩니다."),
                        )
                        .font(type_::BODY)
                        .color(t.text_secondary),
                    );
                }
                for w in &snap.workers {
                    main = main.child(line(
                        &w.id,
                        &format!(
                            "{}    /    {}    /    {}",
                            if w.repository.is_empty() {
                                &w.os
                            } else {
                                &w.repository
                            },
                            match w.status.as_str() {
                                "pending" => s.tr("pending", "준비 중"),
                                "busy" => s.tr("busy", "실행 중"),
                                "idle" => s.tr("idle", "유휴"),
                                "draining" => s.tr("draining", "작업 후 종료"),
                                "exited" => s.tr("exited", "종료"),
                                other => other,
                            },
                            w.job_name.as_deref().unwrap_or("—")
                        ),
                        t,
                    ));
                }
            }
            Tab::Cache => {
                main = main.child(
                    row()
                        .gap(12.)
                        .child(metric(
                            s.tr("Used", "사용 중"),
                            format!("{:.1} GB", snap.cache.total_bytes as f64 / 1073741824.),
                            t,
                        ))
                        .child(metric(
                            s.tr("Entries", "항목"),
                            snap.cache.entries.len().to_string(),
                            t,
                        )),
                );
                for entry in snap.cache.entries.iter().take(6) {
                    main = main.child(line(
                        &entry.kind,
                        &format!(
                            "{:.1} MB    /    {}",
                            entry.size_bytes as f64 / 1048576.,
                            if entry.locked {
                                s.tr("Locked", "사용 중")
                            } else {
                                s.tr("Available", "사용 가능")
                            }
                        ),
                        t,
                    ));
                }
            }
            Tab::Priority => main = main.child(routing::settings(s, t)),
            Tab::Router => {
                main = main
                    .child(text(format!("runs-on: {}", snap.mac_label)).font(TextStyle::new(18., 600.).mono()).color(t.text))
                    .child(text(s.tr("Paste this line into your job. MiniRunner checks the queue and starts workers on demand in repository mode.","작업에 이 줄을 붙여 넣으세요. 저장소 모드에서는 대기 중인 작업에 맞춰 러너를 시작합니다.")).font(type_::BODY).color(t.text_secondary).wrap())
                    .child(button("copy-label", s.tr("Copy runs-on","runs-on 복사"), t, |ui, tx| {
                        if let Some(s) = &ui.snapshot {
                            tx.copy(format!("runs-on: {}", s.mac_label));
                        }
                    }))
                    .child(text(if snap.config.router.enabled {s.tr("Hybrid · enabled","하이브리드 배정 켜짐")} else {s.tr("Hybrid · off · enable in Runner priority","하이브리드 배정 꺼짐 · 러너 우선순위에서 설정")}).font(TextStyle::new(17., 600.)).color(t.text))
                    .child(text(if s.korean {format!("ubuntu-slim으로 배정합니다. 100회분을 남긴 뒤 {} 사용을 검토합니다. 외부 작업에는 요금이 발생할 수 있습니다.",snap.overflow_label)}else{format!("Start on ubuntu-slim. Use {} only after reserving 100 routes. Extra jobs queue locally unless Blacksmith is enabled. Charges are possible.", snap.overflow_label)}).font(type_::BODY).color(t.text_secondary).wrap())
                    .child(line(s.tr("After the budget is reached","예산 소진 시"),s.tr("Queue on this Mac","이 Mac에서 대기"),t))
                    .child(button("hybrid-copy",s.tr("Copy reusable workflow caller","재사용 워크플로 호출 예제 복사"),t,|_,tx|tx.copy(include_str!("../../../examples/hybrid.yml").to_string())))
                    .child(text(s.tr("Set up the shared ledger and secrets, then save route.yml under .github/workflows/.","공유 장부와 시크릿을 설정한 뒤 .github/workflows/ 아래에 route.yml을 저장하세요.")).font(type_::LABEL).color(t.text_secondary).wrap())
                    .child(button("copy-router", s.tr("Copy Router jobs YAML","배정 작업 YAML 복사"), t, |ui, tx| {
                        if let Some(s) = &ui.snapshot {
                            tx.copy(s.route_yaml.clone());
                        }
                    }));
            }
        }
        if let Some(error) = &snap.last_error {
            main = main.child(text(error.clone()).font(type_::LABEL).color(t.text).wrap());
        }
    }
    row()
        .key("shell")
        .w_full()
        .h_full()
        .child(
            col()
                .key("nav")
                .w(180.0)
                .h_full()
                .px(space::S3)
                .py(28.)
                .gap(14.)
                .fill(t.card)
                .child(
                    text("MiniRunner")
                        .font(TextStyle::new(19., 700.))
                        .color(t.text),
                )
                .child(nav(
                    "overview",
                    s.tr("Overview", "개요"),
                    s.tab == Tab::Overview,
                    t,
                    Tab::Overview,
                ))
                .child(nav(
                    "workers",
                    s.tr("Workers", "러너"),
                    s.tab == Tab::Workers,
                    t,
                    Tab::Workers,
                ))
                .child(nav(
                    "containers",
                    s.tr("Containers", "컨테이너"),
                    s.tab == Tab::Containers,
                    t,
                    Tab::Containers,
                ))
                .child(nav(
                    "repos",
                    s.tr("Repositories", "저장소"),
                    s.tab == Tab::Projects,
                    t,
                    Tab::Projects,
                ))
                .child(nav(
                    "priority",
                    s.tr("Runner priority", "러너 우선순위"),
                    s.tab == Tab::Priority,
                    t,
                    Tab::Priority,
                ))
                .child(nav(
                    "cache",
                    s.tr("Cache", "캐시"),
                    s.tab == Tab::Cache,
                    t,
                    Tab::Cache,
                ))
                .child(nav(
                    "router",
                    s.tr("Workflow", "워크플로"),
                    s.tab == Tab::Router,
                    t,
                    Tab::Router,
                ))
                .child(button(
                    "pause",
                    if s.snapshot.as_ref().is_some_and(|snap| snap.manual_pause) {
                        s.tr("Resume", "다시 시작")
                    } else {
                        s.tr("Pause", "일시정지")
                    },
                    t,
                    |ui, _| {
                        if let Ok(snapshot) = ui.host.toggle_pause() {
                            ui.snapshot = Some(snapshot);
                        }
                    },
                )),
        )
        .child(main)
}

fn metric(label: &str, value: String, t: tok::Theme) -> El {
    col()
        .grow(1.)
        .flex_basis(0.)
        .gap(10.)
        .px(18.)
        .py(18.)
        .fill(t.card)
        .radius(14.)
        .border(1., t.card_border)
        .child(
            text(label)
                .font(TextStyle::new(13., 500.))
                .color(t.text_secondary),
        )
        .child(text(value).font(TextStyle::new(25., 650.)).color(t.text))
}

fn line(label: &str, value: &str, t: tok::Theme) -> El {
    row()
        .px(16.)
        .py(14.)
        .gap(16.)
        .fill(t.card)
        .radius(10.)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(13., 500.))
                .color(t.text_secondary)
                .grow(1.),
        )
        .child(text(value).font(TextStyle::new(13., 600.)).color(t.text))
}

fn nav(key: &'static str, label: &'static str, active: bool, t: tok::Theme, tab: Tab) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(32.0)
        .px(space::S3)
        .center_y()
        .radius(radius::MD)
        .fill(if active { tok::accent(0, true) } else { t.card })
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            ui.tab = tab;
            if tab == Tab::Containers {
                containers::load(ui, true);
            }
        })
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn button(
    key: &'static str,
    label: &str,
    t: tok::Theme,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(32.0)
        .px(space::S3)
        .center()
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .on_press(press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn field(
    key: &'static str,
    edit: &TextEdit,
    t: tok::Theme,
    access: fn(&mut Ui) -> &mut TextEdit,
) -> El {
    row()
        .key(key)
        .center_y()
        .h(40.0)
        .px(space::S2)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .child(
            text_input(edit, type_::BODY)
                .key(format!("{key}-input"))
                .label(key)
                .grow(1.)
                .color(t.text)
                .on_edit(access),
        )
}

impl Ui {
    fn tr<'a>(&self, english: &'a str, korean: &'a str) -> &'a str {
        if self.korean {
            korean
        } else {
            english
        }
    }
}

fn load_wizard(ui: &mut Ui, c: &Config) {
    ui.runtime = c.runners.linux_runtime;
    ui.hybrid = c.router.enabled;
    ui.policy = c.router.clone();
    ui.routing = routing::Fields::new(&ui.policy);
    ui.app_mode = c.github.auth_mode == minirunner_core::config::AuthMode::GithubApp;
    ui.github = github_setup::Setup::from_config(c);
    ui.target = TextEdit::new(if !c.github.repositories.is_empty() {
        c.github.repositories.join(", ")
    } else if c.github.target != "your-org-or-repo" {
        c.github.target.clone()
    } else {
        String::new()
    });
    ui.pat = TextEdit::new("").secure();
    ui.slots = TextEdit::new(c.runners.max_concurrent.to_string());
    ui.memory = TextEdit::new(c.runners.container_memory_gb.to_string());
}

fn finish_setup(ui: &mut Ui) {
    let Some(snapshot) = ui.snapshot.as_ref() else {
        ui.message = ui
            .tr("Snapshot is not ready.", "상태 정보를 불러오는 중입니다.")
            .into();
        return;
    };
    let mut config: Config = snapshot.config.clone();
    config.runners.linux_runtime = ui.runtime;
    config.router.enabled = ui.hybrid;
    let targets: Vec<String> = if ui.app_mode {
        if !github_setup::ready(ui) {
            ui.message = ui
                .tr(
                    "Verify GitHub access again.",
                    "GitHub 접근 권한을 다시 확인하세요.",
                )
                .into();
            return;
        }
        let plan = &ui.github.review.as_ref().unwrap().plan;
        config.router.enabled = plan.hybrid;
        if plan.hybrid {
            config.router.publish_state = plan.publish;
            config.router.blacksmith_enabled = plan.blacksmith;
        }
        config.github.app_billing = plan.billing;
        plan.repositories.clone()
    } else {
        ui.target
            .text
            .split(',')
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect()
    };
    let Some(first) = targets.first() else {
        ui.message = ui
            .tr(
                "Choose a repository in step 2.",
                "2단계에서 저장소를 선택하세요.",
            )
            .into();
        return;
    };
    config.github.scope = if first.contains('/') || targets.len() > 1 {
        Scope::Repo
    } else {
        Scope::Org
    };
    config.github.target = first.clone();
    config.github.repositories = if config.github.scope == Scope::Repo {
        targets
    } else {
        vec![]
    };
    config
        .github
        .weights
        .retain(|k, _| config.github.repositories.contains(k));
    config.github.auth_mode = if ui.app_mode {
        minirunner_core::config::AuthMode::GithubApp
    } else {
        minirunner_core::config::AuthMode::Pat
    };
    if ui.app_mode {
        let (app, installation) = ui
            .github
            .review
            .as_ref()
            .unwrap()
            .verified
            .as_ref()
            .unwrap()
            .ids();
        config.github.app_id = app.to_owned();
        config.github.installation_id = installation;
    } else {
        config.github.key_slot.clear();
        config.github.app_id.clear();
        config.github.installation_id.clear();
    }
    let (Ok(slots), Ok(memory)) = (
        ui.slots.text.trim().parse::<u32>(),
        ui.memory.text.trim().parse::<u32>(),
    ) else {
        ui.message = ui
            .tr(
                "Enter whole numbers for slots and memory.",
                "슬롯과 메모리는 정수로 입력하세요.",
            )
            .into();
        return;
    };
    config.runners.max_concurrent = slots;
    config.runners.max_idle = config.runners.max_idle.min(slots);
    config.runners.min_idle = config.runners.min_idle.min(slots);
    config.runners.container_memory_gb = memory;
    config.runners.node_max_old_space_mb = config
        .runners
        .node_max_old_space_mb
        .min(config.runners.container_memory_gb.saturating_mul(1024));
    if let Err(error) = config.validate() {
        ui.message = error.to_string();
        return;
    }
    let pat = ui.pat.text.trim().to_string();
    if !ui.app_mode && pat.is_empty() && !snapshot.credentials.pat_configured {
        ui.message = ui
            .tr(
                "Enter a GitHub PAT in step 2.",
                "2단계에서 GitHub PAT를 입력하세요.",
            )
            .into();
        return;
    }
    if !ui.app_mode && !pat.is_empty() {
        if let Err(err) = ui.host.set_secret(ACCOUNT_PAT, &pat) {
            ui.message = err;
            return;
        }
    }
    config.onboarding_completed = true;
    let result = if ui.app_mode {
        let r = ui.github.review.as_ref().unwrap();
        ui.host
            .enable_app(config, &r.base, r.verified.as_ref().unwrap())
    } else {
        ui.host.save_config(config)
    };
    match result {
        Ok(saved) => {
            ui.pat = TextEdit::new("").secure();
            ui.policy = saved.config.router.clone();
            ui.routing = routing::Fields::new(&ui.policy);
            ui.github.review = None;
            ui.page = 0;
            ui.snapshot = Some(saved);
            ui.wizard = false;
            ui.message.clear();
        }
        Err(err) => ui.message = err,
    }
}

fn tray_icon() -> TrayIcon {
    let png = include_bytes!("../../../resources/icons/32x32.png");
    TrayIcon::from_png(png)
        .unwrap_or_else(|_| TrayIcon::rgba(1, 1, vec![0, 0, 0, 255]))
        .template(true)
}

fn tray_menu(paused: bool, korean: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::Action {
            id: "open".into(),
            label: if korean {
                "대시보드 열기"
            } else {
                "Open Dashboard"
            }
            .into(),
            enabled: true,
        },
        TrayItem::Action {
            id: "pause".into(),
            label: match (paused, korean) {
                (true, true) => "다시 시작",
                (false, true) => "일시정지",
                (true, false) => "Resume",
                (false, false) => "Pause",
            }
            .into(),
            enabled: true,
        },
        TrayItem::Action {
            id: "quit".into(),
            label: if korean { "종료" } else { "Quit" }.into(),
            enabled: true,
        },
    ]
}

#[cfg(any(debug_assertions, test))]
pub mod preview;
