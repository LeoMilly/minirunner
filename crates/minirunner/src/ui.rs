use std::sync::{Arc, Mutex};

use minirunner_core::config::{Config, Scope};
use minirunner_core::connect::EnvironmentReport;
use minirunner_core::engine::Snapshot;
use minirunner_core::secrets::ACCOUNT_PAT;
use minirunner_host::{collect_environment, install_colima, Host};
use rune::tok::{self, radius, space, type_};
use rune::{
    col, row, text, text_input, App, AppHandle, Cx, El, TextEdit, Tray, TrayEvent, TrayIcon,
    TrayItem, TraySpec, Tx,
};

struct Ui {
    host: Arc<Host>,
    snapshot: Option<Snapshot>,
    environment: Option<EnvironmentReport>,
    tab: Tab,
    wizard: bool,
    step: u8,
    target: TextEdit,
    pat: TextEdit,
    slots: TextEdit,
    memory: TextEdit,
    message: String,
    colima_log: String,
    busy: bool,
    handle: Option<AppHandle<Ui>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Workers,
    Cache,
    Router,
}

fn init_placeholder() -> Ui {
    Ui {
        host: Host::open().unwrap_or_else(|err| {
            eprintln!("{err}");
            std::process::exit(1);
        }),
        snapshot: None,
        environment: None,
        tab: Tab::Overview,
        wizard: true,
        step: 1,
        target: TextEdit::new(""),
        pat: TextEdit::new(""),
        slots: TextEdit::new("2"),
        memory: TextEdit::new("6"),
        message: String::new(),
        colima_log: String::new(),
        busy: false,
        handle: None,
    }
}

pub fn run() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let _guard = runtime.enter();
    std::thread::spawn(move || {
        runtime.block_on(std::future::pending::<()>());
    });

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
        .menu(tray_menu(false))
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
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        ticker.update(|ui, _| refresh(ui));
        if let Ok(guard) = tray_tick.lock() {
            if let Some(tray) = guard.as_ref() {
                let title = ticker_title(&ticker);
                tray.set_title(&title);
            }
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

fn ticker_title(handle: &AppHandle<Ui>) -> String {
    let slot = Arc::new(Mutex::new(String::from("0/0")));
    let out = slot.clone();
    handle.update(move |ui, _| {
        if let Some(snapshot) = &ui.snapshot {
            let running = snapshot.active_slots + snapshot.idle_slots;
            if let Ok(mut guard) = out.lock() {
                *guard = format!("{running}/{}", snapshot.max_concurrent);
            }
        }
    });
    std::thread::sleep(std::time::Duration::from_millis(20));
    slot.lock()
        .map(|guard| guard.clone())
        .unwrap_or_else(|_| "0/0".into())
}

fn refresh(ui: &mut Ui) {
    if let Ok(snapshot) = ui.host.snapshot() {
        if ui.target.text.is_empty() {
            ui.target = TextEdit::new(snapshot.config.github.target.clone());
            ui.slots = TextEdit::new(snapshot.config.runners.max_concurrent.to_string());
            ui.memory = TextEdit::new(snapshot.config.runners.container_memory_gb.to_string());
        }
        ui.wizard = !snapshot.config.onboarding_completed;
        ui.snapshot = Some(snapshot);
    }
    if ui.environment.is_none() {
        if let Ok(root) = ui.host.cache_root() {
            ui.environment = Some(collect_environment(root));
        }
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
    let mut page = col()
        .key("wizard")
        .w_full()
        .h_full()
        .px(space::S6)
        .py(space::S6)
        .gap(space::S3)
        .child(text("MiniRunner setup").font(type_::TITLE).color(t.text))
        .child(
            text(format!("Step {} of 3", s.step))
                .font(type_::LABEL)
                .color(t.text),
        );
    match s.step {
        1 => {
            page = page.child(
                text(
                    "Linux workers use Colima on this Mac. The VM size follows this machine's RAM.",
                )
                .font(type_::BODY)
                .color(t.text)
                .wrap(),
            );
            if let Some(report) = &s.environment {
                for card in &report.cards {
                    page = page.child(
                        text(format!(
                            "{} · {} · {}",
                            card.title, card.health, card.detail
                        ))
                        .font(type_::LABEL)
                        .color(t.text),
                    );
                }
            }
            page = page.child(button(
                "install-colima",
                if s.busy {
                    "Installing…"
                } else {
                    "Install and start Colima"
                },
                t,
                |ui, _| {
                    start_colima(ui);
                },
            ));
            if !s.colima_log.is_empty() {
                page = page.child(
                    text(s.colima_log.clone())
                        .font(type_::LABEL)
                        .color(t.text)
                        .wrap(),
                );
            }
        }
        2 => {
            page = page
                .child(
                    text("Private GitHub target")
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(field("target", &s.target, t, |ui| &mut ui.target))
                .child(
                    text("GitHub PAT, stored in the Keychain")
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(field("pat", &s.pat, t, |ui| &mut ui.pat));
        }
        _ => {
            page = page
                .child(text("Slots").font(type_::LABEL).color(t.text))
                .child(field("slots", &s.slots, t, |ui| &mut ui.slots))
                .child(
                    text("Memory per slot (GB)")
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(field("memory", &s.memory, t, |ui| &mut ui.memory))
                .child(button("finish", "Finish setup", t, |ui, _| {
                    finish_setup(ui)
                }));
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
    page.child(
        row()
            .gap(space::S2)
            .child(button("back", "Back", t, |ui, _| {
                ui.step = ui.step.saturating_sub(1).max(1);
            }))
            .child(button("next", "Next", t, |ui, _| {
                if ui.step < 3 {
                    ui.step += 1;
                }
            })),
    )
}

fn dashboard(s: &Ui, t: tok::Theme) -> El {
    let snapshot = s.snapshot.as_ref();
    let header = snapshot
        .map(|snap| {
            format!(
                "{} / {} workers · free {}",
                snap.active_slots + snap.idle_slots,
                snap.max_concurrent,
                snap.free_slots
            )
        })
        .unwrap_or_else(|| "Loading".into());
    let mut main = col()
        .grow(1.0)
        .min_h(0.0)
        .px(space::S6)
        .py(space::S3)
        .gap(space::S3);
    main = main.child(text(header).font(type_::TITLE).color(t.text));
    if let Some(snap) = snapshot {
        match s.tab {
            Tab::Overview => {
                main = main
                    .child(metric("CPU", format!("{:.0}%", snap.cpu_percent), t))
                    .child(metric(
                        "Memory",
                        format!("{:.0}% · {}", snap.mem_used_percent, snap.mem_pressure),
                        t,
                    ))
                    .child(metric(
                        "Disk",
                        format!("{:.1} GB free", snap.disk_free_gb),
                        t,
                    ))
                    .child(metric("Overflow", snap.overflow_label.clone(), t))
                    .child(metric(
                        "Actions minutes this month",
                        snap.billing_used_minutes
                            .map(|m| format!("{m:.1}"))
                            .unwrap_or_else(|| "Unavailable".into()),
                        t,
                    ))
                    .child(metric(
                        "Actions compute · net amount",
                        snap.billing_net_amount
                            .map(|v| format!("USD {v:.2}"))
                            .unwrap_or_else(|| "Unavailable".into()),
                        t,
                    ));
            }
            Tab::Workers => {
                for worker in &snap.workers {
                    main = main.child(
                        text(format!(
                            "{} · {} · {} · {}",
                            worker.id,
                            worker.os,
                            worker.status,
                            worker.job_name.clone().unwrap_or_else(|| "—".into())
                        ))
                        .font(type_::BODY)
                        .color(t.text),
                    );
                }
            }
            Tab::Cache => {
                main = main.child(
                    text(format!(
                        "{} entries · {} bytes",
                        snap.cache.entries.len(),
                        snap.cache.total_bytes
                    ))
                    .font(type_::BODY)
                    .color(t.text)
                    .wrap(),
                );
            }
            Tab::Router => {
                main = main.child(
                    text(snap.route_yaml.clone())
                        .font(type_::LABEL)
                        .color(t.text)
                        .wrap(),
                );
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
                .py(space::S3)
                .gap(space::S2)
                .fill(t.card)
                .child(text("MiniRunner").font(type_::TITLE).color(t.text))
                .child(nav(
                    "overview",
                    "Overview",
                    s.tab == Tab::Overview,
                    t,
                    Tab::Overview,
                ))
                .child(nav(
                    "workers",
                    "Workers",
                    s.tab == Tab::Workers,
                    t,
                    Tab::Workers,
                ))
                .child(nav("cache", "Cache", s.tab == Tab::Cache, t, Tab::Cache))
                .child(nav(
                    "router",
                    "Router",
                    s.tab == Tab::Router,
                    t,
                    Tab::Router,
                ))
                .child(button("pause", "Pause or resume", t, |ui, _| {
                    if let Ok(snapshot) = ui.host.toggle_pause() {
                        ui.snapshot = Some(snapshot);
                    }
                })),
        )
        .child(main)
}

fn metric(label: &str, value: String, t: tok::Theme) -> El {
    col()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(t.text))
        .child(text(value).font(type_::BODY).color(t.text))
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
        .fill(if active { t.indicator } else { t.card })
        .on_press(move |ui: &mut Ui, _: &mut Tx| ui.tab = tab)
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
        .h(32.0)
        .px(space::S2)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .child(
            text_input(edit, type_::BODY)
                .key(format!("{key}-input"))
                .color(t.text)
                .on_edit(access),
        )
}

fn start_colima(ui: &mut Ui) {
    if ui.busy {
        return;
    }
    ui.busy = true;
    ui.message = "Installing Colima…".into();
    let Some(handle) = ui.handle.clone() else {
        ui.busy = false;
        return;
    };
    let root = ui
        .host
        .cache_root()
        .unwrap_or_else(|_| std::path::PathBuf::from("/"));
    std::thread::spawn(move || {
        let result = install_colima(root);
        handle.update(move |ui, _| {
            ui.busy = false;
            match result {
                Ok(done) => {
                    ui.colima_log = done.log;
                    ui.message = done.detail;
                    ui.environment = Some(done.environment);
                }
                Err(err) => ui.message = err,
            }
        });
    });
}

fn finish_setup(ui: &mut Ui) {
    let Some(mut snapshot) = ui.snapshot.clone() else {
        ui.message = "Snapshot is not ready.".into();
        return;
    };
    let mut config: Config = snapshot.config.clone();
    config.github.scope = if ui.target.text.contains('/') {
        Scope::Repo
    } else {
        Scope::Org
    };
    config.github.target = ui.target.text.trim().to_string();
    config.github.auth_mode = minirunner_core::config::AuthMode::Pat;
    if let Ok(slots) = ui.slots.text.trim().parse::<u32>() {
        config.runners.max_concurrent = slots.max(1);
        config.runners.max_idle = config
            .runners
            .max_idle
            .min(config.runners.max_concurrent)
            .max(1);
    }
    if let Ok(memory) = ui.memory.text.trim().parse::<u32>() {
        config.runners.container_memory_gb = memory.max(1);
    }
    let pat = ui.pat.text.trim().to_string();
    if !pat.is_empty() {
        if let Err(err) = ui.host.set_secret(ACCOUNT_PAT, &pat) {
            ui.message = err;
            return;
        }
    }
    config.onboarding_completed = true;
    match ui.host.save_config(config) {
        Ok(saved) => {
            ui.snapshot = Some(saved);
            ui.wizard = false;
            ui.message.clear();
        }
        Err(err) => ui.message = err,
    }
    let _ = &mut snapshot;
}

fn tray_icon() -> TrayIcon {
    let png = include_bytes!("../../../src-tauri/icons/32x32.png");
    TrayIcon::from_png(png)
        .unwrap_or_else(|_| TrayIcon::rgba(1, 1, vec![0, 0, 0, 255]))
        .template(true)
}

fn tray_menu(paused: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::Action {
            id: "open".into(),
            label: "Open Dashboard".into(),
            enabled: true,
        },
        TrayItem::Action {
            id: "pause".into(),
            label: if paused {
                "Resume".into()
            } else {
                "Pause".into()
            },
            enabled: true,
        },
        TrayItem::Action {
            id: "quit".into(),
            label: "Quit".into(),
            enabled: true,
        },
    ]
}
