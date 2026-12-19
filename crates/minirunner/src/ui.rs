use std::sync::{Arc, Mutex};

use minirunner_core::config::{Config, LinuxRuntime, Scope};
use minirunner_core::connect::EnvironmentReport;
use minirunner_core::engine::Snapshot;
use minirunner_core::secrets::ACCOUNT_PAT;
use minirunner_host::{collect_environment, install_colima, Host};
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
        target: TextEdit::new(""),
        pat: TextEdit::new("").secure(),
        slots: TextEdit::new("2"),
        memory: TextEdit::new("6"),
        message: String::new(),
        colima_log: String::new(),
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
        if ui.snapshot.is_none() {
            ui.runtime = snapshot.config.runners.linux_runtime;
            if snapshot.config.github.target != "your-org-or-repo" {
                ui.target = TextEdit::new(snapshot.config.github.target.clone());
            }
            ui.slots = TextEdit::new(snapshot.config.runners.max_concurrent.to_string());
            ui.memory = TextEdit::new(snapshot.config.runners.container_memory_gb.to_string());
        }
        if ui.snapshot.is_none() {
            ui.wizard = !snapshot.config.onboarding_completed;
        }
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
        .child(
            text("MINIRUNNER    /    SETUP")
                .font(type_::TITLE)
                .color(tok::accent(0, true)),
        )
        .child(
            text(match s.step {
                1 => "Choose a Linux runtime",
                2 => "Connect a private repository",
                _ => "Set your worker budget",
            })
            .font(TextStyle::new(27., 650.))
            .color(t.text),
        )
        .child(
            text(format!("Step {} of 3", s.step))
                .font(type_::LABEL)
                .color(t.text),
        );
    match s.step {
        1 => {
            page=page.child(row().gap(10.)
                .child(button("colima",if s.runtime==LinuxRuntime::Colima{"●   Colima"}else{"Colima"},t,|ui,_|ui.runtime=LinuxRuntime::Colima))
                .child(button("docker",if s.runtime==LinuxRuntime::Docker{"●   Docker Desktop"}else{"Docker Desktop"},t,|ui,_|ui.runtime=LinuxRuntime::Docker)))
                .child(text(if s.runtime==LinuxRuntime::Colima {"Colima uses a local Linux VM sized for this Mac."}else{"Open Docker Desktop before continuing. MiniRunner uses the desktop-linux context."}).font(type_::BODY).color(t.text_secondary));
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
            if s.runtime == LinuxRuntime::Colima {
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
            }
            if !s.colima_log.is_empty() {
                page = page.child(
                    text(
                        s.colima_log
                            .lines()
                            .rev()
                            .take(2)
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                    .font(type_::LABEL)
                    .color(t.text)
                    .wrap(),
                );
            }
        }
        2 => {
            page = page
                .child(
                    text("GitHub target  ·  owner/repository or organization")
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
                .child(text("Maximum slots (automatic scaling)").font(type_::LABEL).color(t.text))
                .child(field("slots", &s.slots, t, |ui| &mut ui.slots))
                .child(
                    text("Memory per slot (GB)")
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(field("memory", &s.memory, t, |ui| &mut ui.memory))
                .child(
                    text("CPU and available memory determine how many workers can run, up to this limit.")
                        .font(type_::BODY)
                        .color(t.text_secondary),
                )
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
    let mut actions = row().gap(space::S2);
    if s.step > 1 {
        actions = actions.child(button("back", "Back", t, |ui, _| {
            ui.step -= 1;
            ui.message.clear();
        }));
    }
    if s.step < 3 {
        actions = actions.child(button("next", "Next", t, |ui, _| {
            ui.step += 1;
            ui.message.clear();
        }));
    }
    page.child(actions)
}

fn dashboard(s: &Ui, t: tok::Theme) -> El {
    let title = match s.tab {
        Tab::Overview => "Overview",
        Tab::Workers => "Workers",
        Tab::Cache => "Cache",
        Tab::Router => "Workflow",
    };
    let mut main = col()
        .grow(1.)
        .min_w(0.)
        .px(28.)
        .py(26.)
        .gap(16.)
        .child(text(title).font(TextStyle::new(27., 650.)).color(t.text));
    if let Some(snap) = &s.snapshot {
        let active = snap.active_slots;
        let runtime = match snap.config.runners.linux_runtime {
            LinuxRuntime::Colima => "Colima",
            LinuxRuntime::Docker => "Docker Desktop",
        };
        main = main.child(
            text(format!(
                "{}    /    {}    /    {}",
                snap.config.github.target,
                runtime,
                if snap.paused { "Paused" } else { "Monitoring" }
            ))
            .font(type_::BODY)
            .color(t.text_secondary),
        );
        match s.tab {
            Tab::Overview => {
                main = main
                    .child(
                        row()
                            .gap(12.)
                            .child(metric("Running", active.to_string(), t))
                            .child(metric("Free slots", snap.free_slots.to_string(), t))
                            .child(metric(
                                "Current limit / max",
                                format!("{} / {}", snap.concurrency_cap, snap.max_concurrent),
                                t,
                            )),
                    )
                    .child(
                        text("This Mac")
                            .font(TextStyle::new(17., 600.))
                            .color(t.text),
                    )
                    .child(
                        row()
                            .gap(12.)
                            .child(metric("CPU", format!("{:.0}%", snap.cpu_percent), t))
                            .child(metric(
                                "Memory",
                                format!("{:.0}%", snap.mem_used_percent),
                                t,
                            ))
                            .child(metric(
                                "Disk free",
                                format!("{:.1} GB", snap.disk_free_gb),
                                t,
                            )),
                    )
                    .child(
                        text("Workflow")
                            .font(TextStyle::new(17., 600.))
                            .color(t.text),
                    )
                    .child(line("runs-on", &snap.mac_label, t))
                    .child(line("When all slots are busy", "Queue on GitHub", t));
                if let Some(minutes) = snap.billing_used_minutes {
                    main = main.child(line(
                        "Monthly Actions usage",
                        &format!("{minutes:.0} min"),
                        t,
                    ));
                }
                if let Some(amount) = snap.billing_net_amount {
                    main = main.child(line("Net compute cost", &format!("USD {amount:.2}"), t));
                }
            }
            Tab::Workers => {
                if snap.workers.is_empty() {
                    main = main.child(
                        text("No workers online. Check the runtime and GitHub connection.")
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    );
                }
                for w in &snap.workers {
                    main = main.child(line(
                        &w.id,
                        &format!(
                            "{}    /    {}    /    {}",
                            w.os,
                            w.status,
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
                            "Used",
                            format!("{:.1} GB", snap.cache.total_bytes as f64 / 1073741824.),
                            t,
                        ))
                        .child(metric("Entries", snap.cache.entries.len().to_string(), t)),
                );
                for entry in snap.cache.entries.iter().take(6) {
                    main = main.child(line(
                        &entry.kind,
                        &format!(
                            "{:.1} MB    /    {}",
                            entry.size_bytes as f64 / 1048576.,
                            if entry.locked { "Locked" } else { "Available" }
                        ),
                        t,
                    ));
                }
            }
            Tab::Router => {
                main = main
                    .child(text(format!("runs-on: {}", snap.mac_label)).font(TextStyle::new(18., 600.).mono()).color(t.text))
                    .child(text("Paste this line into your job. GitHub waits for an idle runner with this label.").font(type_::BODY).color(t.text_secondary).wrap())
                    .child(button("copy-label", "Copy runs-on", t, |ui, tx| {
                        if let Some(s) = &ui.snapshot {
                            tx.copy(format!("runs-on: {}", s.mac_label));
                        }
                    }))
                    .child(text("Advanced · Optional Router").font(TextStyle::new(17., 600.)).color(t.text))
                    .child(text(format!("Route on this Mac. Use {} only with estimated GitHub credit. Extra jobs queue locally unless Blacksmith is enabled. Charges are possible.", snap.overflow_label)).font(type_::BODY).color(t.text_secondary).wrap())
                    .child(line("Actions variable", &snap.config.router.state_variable, t))
                    .child(button("copy-router", "Copy Router jobs YAML", t, |ui, tx| {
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
                    "Workflow",
                    s.tab == Tab::Router,
                    t,
                    Tab::Router,
                ))
                .child(button(
                    "pause",
                    if s.snapshot.as_ref().is_some_and(|snap| snap.manual_pause) {
                        "Resume"
                    } else {
                        "Pause"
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
    let Some(snapshot) = ui.snapshot.as_ref() else {
        ui.message = "Snapshot is not ready.".into();
        return;
    };
    let mut config: Config = snapshot.config.clone();
    config.runners.linux_runtime = ui.runtime;
    config.github.scope = if ui.target.text.contains('/') {
        Scope::Repo
    } else {
        Scope::Org
    };
    config.github.target = ui.target.text.trim().to_string();
    config.github.auth_mode = minirunner_core::config::AuthMode::Pat;
    let (Ok(slots), Ok(memory)) = (
        ui.slots.text.trim().parse::<u32>(),
        ui.memory.text.trim().parse::<u32>(),
    ) else {
        ui.message = "Enter whole numbers for slots and memory.".into();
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
    if pat.is_empty() && !snapshot.credentials.pat_configured {
        ui.message = "Enter a GitHub PAT in step 2.".into();
        return;
    }
    if !pat.is_empty() {
        if let Err(err) = ui.host.set_secret(ACCOUNT_PAT, &pat) {
            ui.message = err;
            return;
        }
    }
    config.onboarding_completed = true;
    match ui.host.save_config(config) {
        Ok(saved) => {
            ui.pat = TextEdit::new("").secure();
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

#[cfg(debug_assertions)]
pub mod preview;
