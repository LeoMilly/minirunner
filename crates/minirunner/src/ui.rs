use std::sync::{Arc, Mutex};

use minirunner_core::config::{Config, LinuxRuntime, Scope};
use minirunner_core::connect::EnvironmentReport;
use minirunner_core::engine::Snapshot;
use minirunner_core::secrets::ACCOUNT_PAT;
use minirunner_host::{collect_environment, env::HelperStatus, Host};
mod activity;
mod cache;
mod containers;
mod free_pool;
mod github_setup;
mod install;
mod modes;
mod prerequisites;
mod routing;
mod setup;
mod visual;
mod workflow;
use rune::tok::{self, radius, space, type_};
use rune::{
    col, row, text, text_input, App, AppHandle, Cx, El, TextEdit, TextStyle, Tray, TrayEvent,
    TrayIcon, TrayItem, TraySpec, Tx,
};
use visual::{icon, ink, rgb};

struct Ui {
    logo: rune::Pixels,
    host: std::sync::LazyLock<Arc<Host>>,
    snapshot: Option<Snapshot>,
    environment: Option<EnvironmentReport>,
    tab: Tab,
    wizard: bool,
    step: u8,
    runtime: LinuxRuntime,
    github: github_setup::Setup,
    mode: modes::Selection,
    app_mode: bool,
    hybrid: bool,
    policy: minirunner_core::config::RouterConfig,
    routing: routing::Fields,
    notice: String,
    docker_notice: String,
    page: usize,
    target: TextEdit,
    pat: TextEdit,
    slots: TextEdit,
    memory: TextEdit,
    message: String,
    korean: bool,
    #[cfg(debug_assertions)]
    preview_dark: Option<bool>,
    advanced_policy: bool,
    supervisor_running: bool,
    show_tools: bool,
    adjust_limits: bool,
    limits_edited: bool,
    helper: HelperStatus,
    install: install::Selection,
    containers: containers::Viewer,
    guide: workflow::Guide,
    cache: cache::Controls,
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
    let locale = minirunner_core::config::default_config_path().with_file_name("locale");
    if let Ok(value) = std::fs::read_to_string(locale) {
        return value.trim().split(['-', '_']).next() == Some("ko");
    }
    static KOREAN: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let preferred = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                s.split(|c: char| !c.is_ascii_alphabetic())
                    .find(|p| !p.is_empty())
                    .map(str::to_owned)
            });
        preferred.as_deref() == Some("ko")
    });
    *KOREAN
}

fn language(s: &Ui, t: tok::Theme) -> El {
    subtle(
        "language",
        visual::GLOBE,
        s.tr("한국어", "English"),
        t,
        |u, _| {
            u.korean = !u.korean;
            let file = minirunner_core::config::default_config_path().with_file_name("locale");
            if let Err(err) = std::fs::write(file, u.tr("en", "ko")) {
                if u.wizard {
                    u.message = err.to_string();
                } else {
                    u.notice = err.to_string();
                }
            }
        },
    )
}

fn product(s: &Ui, t: tok::Theme) -> El {
    row()
        .center_y()
        .gap(10.)
        .child(rune::el().size(30., 30.).pixels(&s.logo))
        .child(
            text("MiniRunner")
                .font(TextStyle::new(18., 700.))
                .color(t.text),
        )
}

fn init_placeholder() -> Ui {
    let logo = rune::Pixels::new();
    if let Ok(icon) = TrayIcon::from_png(include_bytes!("../../../resources/icons/128x128.png")) {
        logo.set(icon.width, icon.height, icon.rgba);
    }
    Ui {
        logo,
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
        mode: modes::Selection::empty(),
        app_mode: true,
        hybrid: false,
        policy: Default::default(),
        routing: routing::Fields::new(&Default::default()),
        notice: String::new(),
        docker_notice: String::new(),
        page: 0,
        target: TextEdit::new(""),
        pat: TextEdit::new("").secure(),
        slots: TextEdit::new("2"),
        memory: TextEdit::new("6"),
        message: String::new(),
        korean: korean_locale(),
        #[cfg(debug_assertions)]
        preview_dark: None,
        advanced_policy: false,
        supervisor_running: false,
        show_tools: false,
        adjust_limits: false,
        limits_edited: false,
        helper: HelperStatus::Unknown,
        install: Default::default(),
        containers: Default::default(),
        guide: Default::default(),
        cache: Default::default(),
        busy: false,
        handle: None,
    }
}

pub fn run() {
    let app = App::new(rune::AppSpec::<Ui> {
        min_size: Some((840., 520.)),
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
                let title = if !snapshot.config.onboarding_completed {
                    ui.tr("Set up", "설정 필요").to_string()
                } else if !ui.supervisor_running
                    || snapshot.paused
                    || snapshot.docker_unavailable
                    || snapshot.last_error.is_some()
                {
                    activity::state(ui, snapshot).0.to_owned()
                } else if ui.korean {
                    format!(
                        "실행 {} · 여유 {}",
                        snapshot.active_slots, snapshot.free_slots
                    )
                } else {
                    format!(
                        "{} running · {} free",
                        snapshot.active_slots, snapshot.free_slots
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
    ui.supervisor_running = ui.host.supervisor_running();
    let mut engine_changed = false;
    if let Ok(snapshot) = ui.host.snapshot() {
        engine_changed = ui
            .snapshot
            .as_ref()
            .is_some_and(|old| old.docker_unavailable != snapshot.docker_unavailable);
        if engine_changed || !snapshot.docker_unavailable {
            ui.docker_notice.clear();
        }
        if ui.snapshot.is_none() {
            load_wizard(ui, &snapshot.config);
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
    if ui.tab == Tab::Cache && !ui.wizard {
        ui.cache.last = minirunner_host::cleanup::last_cleanup();
    }
    if ui.tab == Tab::Containers && !ui.wizard {
        containers::load(ui, engine_changed);
    }
}

fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    let dark = cx.system_dark();
    #[cfg(debug_assertions)]
    let dark = s.preview_dark.unwrap_or(dark);
    let t = visual::theme(dark);
    cx.focus_ring(2., 2., t.indicator);
    let size = cx.window_size();
    let body = if s.wizard {
        setup::view(s, t, size)
    } else {
        dashboard(s, t)
    };
    col().key("root").w_full().h_full().fill(t.bg).child(body)
}

fn brand() -> rune::Color {
    rgb(0x4566e8)
}

fn heading(t: tok::Theme, label: &str) -> El {
    text(label).font(TextStyle::new(16., 620.)).color(t.text)
}

fn caption(t: tok::Theme, label: &str) -> El {
    text(label)
        .font(TextStyle::new(13., 430.).lh(19.))
        .color(t.text_secondary)
        .wrap()
}

fn panel(t: tok::Theme) -> El {
    col()
        .gap(10.)
        .px(18.)
        .py(16.)
        .fill(t.card)
        .radius(radius::LG)
        .border(1., t.card_border)
}

fn primary(key: &'static str, label: &str, press: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let mark = match key {
        "connect-github" | "create" => visual::OPEN,
        "finish" => visual::CHECK,
        _ => visual::NEXT,
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(label)
        .h(39.)
        .px(17.)
        .gap(10.)
        .center()
        .radius(10.)
        .gradient(rgb(0x5378f7), brand())
        .border(1., rune::Color::WHITE.alpha(0.15))
        .shadow(2., 5., brand().alpha(0.18))
        .hover(rune::Color::WHITE.alpha(0.09))
        .press(rune::Color::BLACK.alpha(0.10))
        .on_press(press)
        .child(
            text(label)
                .font(TextStyle::new(13.5, 610.))
                .color(rune::Color::WHITE),
        )
        .child(icon(mark, 16., rune::Color::WHITE))
}

fn subtle(
    key: impl Into<String>,
    mark: &str,
    label: &str,
    t: tok::Theme,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .label(label)
        .h(32.)
        .px(9.)
        .gap(7.)
        .center()
        .radius(8.)
        .hover(t.hover)
        .press(t.press)
        .on_press(press)
        .child(icon(mark, 16., t.text_secondary))
        .child(
            text(label)
                .font(TextStyle::new(13., 520.))
                .color(t.text_secondary),
        )
}

fn segment(
    key: &'static str,
    mark: &str,
    label: &str,
    on: bool,
    t: tok::Theme,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let c = if on { t.indicator } else { t.text_secondary };
    row()
        .key(key)
        .role("radio")
        .checked(on)
        .focusable(true)
        .label(label)
        .h(35.)
        .grow(1.)
        .flex_basis(0.)
        .center()
        .gap(8.)
        .radius(8.)
        .fill(if on { t.card } else { rune::Color::TRANSPARENT })
        .border(
            1.,
            if on {
                t.card_border
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .shadow(
            1.,
            2.,
            if on {
                t.shadow
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .motion(tok::motion::SNAPPY)
        .hover(t.hover)
        .press(t.press)
        .on_press(press)
        .child(icon(mark, 17., c))
        .child(
            text(label)
                .font(TextStyle::new(13.5, if on { 620. } else { 500. }))
                .color(if on { t.text } else { c }),
        )
}

fn segments(t: tok::Theme, label: &str) -> El {
    row()
        .role("radiogroup")
        .label(label)
        .padding(3.)
        .gap(3.)
        .radius(11.)
        .fill(ink(t, 0x0c0e14, 0xe9ecf3))
        .border(1., t.separator)
}

fn dashboard(s: &Ui, t: tok::Theme) -> El {
    let title = match s.tab {
        Tab::Overview => s.tr("Overview", "개요"),
        Tab::Workers => s.tr("Workers", "러너"),
        Tab::Containers => s.tr("Containers", "컨테이너"),
        Tab::Projects => s.tr("Repositories", "저장소"),
        Tab::Cache => s.tr("Cache", "캐시"),
        Tab::Router => s.tr("Workflow", "워크플로"),
        Tab::Priority => modes::settings_title(s),
    };
    let mut main = col()
        .key(format!("content-{}", s.tab as u8))
        .grow(1.)
        .min_w(0.)
        .h_full()
        .px(28.)
        .py(24.)
        .gap(20.)
        .scroll(rune::ScrollSpec::default());
    if let Some(snap) = &s.snapshot {
        main = main.child(activity::header(s, snap, t, title));
        if !s.notice.is_empty() && (s.tab != Tab::Priority || snap.config.is_fixed()) {
            main = main.child(caption(t, &s.notice));
        }
        if s.supervisor_running && snap.docker_unavailable && !snap.draining {
            main = main.child(prerequisites::retry_panel(s, snap, t));
        }
        if let Some(error) = &snap.last_error {
            main = main.child(
                row()
                    .min_w(0.)
                    .gap(10.)
                    .px(15.)
                    .py(12.)
                    .radius(10.)
                    .fill(visual::warning(t).alpha(0.08))
                    .child(icon(visual::ALERT, 17., visual::warning(t)))
                    .child(
                        text(error.clone())
                            .font(type_::LABEL)
                            .color(visual::warning(t))
                            .grow(1.)
                            .min_w(0.)
                            .wrap_anywhere(),
                    ),
            );
        }
        match s.tab {
            Tab::Overview => main = main.child(activity::overview(s, snap, t)),
            Tab::Projects => main = main.child(activity::repositories(s, snap, t)),
            Tab::Containers => main = main.child(containers::view(s, t)),
            Tab::Workers => main = main.child(activity::jobs(s, snap, t, true)),
            Tab::Cache => main = main.child(cache::view(s, snap, t)),
            Tab::Priority if snap.config.is_fixed() => {
                main = main.child(modes::settings(s, snap, t))
            }
            Tab::Priority => main = main.child(routing::settings(s, t)),
            Tab::Router => main = main.child(workflow::view(s, snap, t)),
        }
    }
    row()
        .key("shell")
        .w_full()
        .h_full()
        .child(sidebar(s, t))
        .child(row().w(1.).h_full().fill(t.separator))
        .child(main)
}

fn sidebar(s: &Ui, t: tok::Theme) -> El {
    let group = |label: &str| {
        text(label)
            .font(TextStyle::new(11.5, 550.))
            .color(t.text_secondary)
            .ml(12.)
            .mt(18.)
            .mb(4.)
    };
    let mut items = col()
        .gap(5.)
        .child(product(s, t).px(9.).mb(11.))
        .child(group(s.tr("Activity", "활동")));
    for (key, mark, title, tab) in [
        (
            "overview",
            visual::OVERVIEW,
            s.tr("Overview", "개요"),
            Tab::Overview,
        ),
        (
            "workers",
            visual::RUNNER,
            s.tr("Runners", "러너"),
            Tab::Workers,
        ),
        (
            "repos",
            visual::REPO,
            s.tr("Repositories", "저장소"),
            Tab::Projects,
        ),
        (
            "router",
            visual::FLOW,
            s.tr("Workflow", "워크플로"),
            Tab::Router,
        ),
        (
            "priority",
            visual::ROUTE,
            modes::settings_title(s),
            Tab::Priority,
        ),
        (
            "containers",
            visual::CUBE,
            s.tr("Containers", "컨테이너"),
            Tab::Containers,
        ),
        ("cache", visual::CACHE, s.tr("Cache", "캐시"), Tab::Cache),
    ] {
        if tab == Tab::Router {
            items = items.child(group(s.tr("Configuration", "설정")));
        }
        let selected = s.tab == tab;
        let c = if selected {
            t.indicator
        } else {
            t.text_secondary
        };
        let mut item = row()
            .key(key)
            .role("button")
            .focusable(true)
            .label(title)
            .center_y()
            .gap(11.)
            .h(36.)
            .px(12.)
            .radius(9.)
            .fill(if selected {
                t.indicator.alpha(0.13)
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(t.hover)
            .press(t.press)
            .motion(tok::motion::SNAPPY)
            .on_press(move |u: &mut Ui, _: &mut Tx| {
                u.navigate(tab);
                if tab == Tab::Cache {
                    u.cache.last = minirunner_host::cleanup::last_cleanup();
                }
                if tab == Tab::Containers {
                    containers::load(u, true);
                }
            })
            .child(icon(mark, 17., c))
            .child(
                text(title)
                    .font(TextStyle::new(13.5, if selected { 620. } else { 490. }))
                    .color(if selected {
                        c
                    } else {
                        ink(t, 0xc6ccda, 0x445169)
                    })
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            );
        if let Some(snap) = &s.snapshot {
            if tab == Tab::Workers && snap.active_slots > 0 {
                item = item.child(
                    row()
                        .center()
                        .size(20., 20.)
                        .radius(6.)
                        .fill(t.indicator.alpha(0.13))
                        .child(
                            text(snap.active_slots.to_string())
                                .font(TextStyle::new(11., 610.))
                                .color(t.indicator),
                        ),
                );
            }
        }
        items = items.child(item);
    }
    col()
        .key("nav")
        .w(192.)
        .h_full()
        .py(24.)
        .px(13.)
        .gap(9.)
        .fill(ink(t, 0x151821, 0xeff2f8))
        .child(
            col()
                .grow(1.)
                .min_h(0.)
                .scroll(rune::ScrollSpec::default())
                .child(items),
        )
        .child(visual::rule(t))
        .child(row().child(language(s, t)))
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

fn button(
    key: impl Into<String>,
    label: &str,
    t: tok::Theme,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .hover(t.hover)
        .press(t.press)
        .label(label)
        .h(33.)
        .px(12.)
        .center()
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .on_press(press)
        .child(text(label).font(TextStyle::new(13., 530.)).color(t.text))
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
    fn navigate(&mut self, tab: Tab) {
        if self.tab != tab {
            self.notice.clear();
            if self.tab == Tab::Router {
                self.guide.cancel_pending();
            }
            self.tab = tab;
        }
    }

    fn tr<'a>(&self, english: &'a str, korean: &'a str) -> &'a str {
        if self.korean {
            korean
        } else {
            english
        }
    }
}

fn open_setup(u: &mut Ui, auto: Option<bool>) {
    let Some(snapshot) = &u.snapshot else { return };
    if !snapshot.workers.is_empty() {
        return;
    }
    let c = snapshot.config.clone();
    load_wizard(u, &c);
    u.wizard = true;
    u.page = 0;
    u.message.clear();
    if let Some(enabled) = auto {
        u.mode.fixed = false;
        u.hybrid = false;
        u.github.pool = false;
        u.github.automatic = enabled;
        u.step = 2;
    } else if prerequisites::uses_linux(u) {
        u.step = 1;
        prerequisites::check(u, false);
    } else {
        u.step = 2;
    }
}

fn load_wizard(ui: &mut Ui, c: &Config) {
    ui.show_tools = false;
    ui.adjust_limits = c.onboarding_completed;
    ui.limits_edited = false;
    ui.advanced_policy = false;
    ui.notice.clear();
    ui.runtime = c.runners.linux_runtime;
    ui.hybrid = c.router.enabled;
    ui.policy = c.router.clone();
    ui.routing = routing::Fields::new(&ui.policy);
    ui.mode = modes::Selection::from_config(c);
    ui.app_mode = c.github.auth_mode != minirunner_core::config::AuthMode::Pat;
    ui.github = if c.is_fixed() {
        github_setup::Setup::from_config(&Config::default())
    } else {
        github_setup::Setup::from_config(c)
    };
    if ui.mode.fixed {
        ui.github.pool = true;
    }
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
    if ui.mode.fixed {
        modes::finish(ui);
        return;
    }
    let Some(snapshot) = ui.snapshot.as_ref() else {
        ui.message = ui
            .tr("Snapshot is not ready.", "상태 정보를 불러오는 중입니다.")
            .into();
        return;
    };
    let mut config: Config = snapshot.config.clone();
    config.runners.linux_runtime = ui.runtime;
    if config.is_fixed() && !ui.app_mode {
        config.router = Default::default();
        config.runners.min_idle = 1;
    }
    config.router.enabled = ui.hybrid;
    config.router.github_auto = ui.github.automatic && !ui.hybrid;
    if ui.app_mode {
        if !github_setup::ready(ui) {
            ui.message = ui
                .tr(
                    "Verify GitHub access again.",
                    "GitHub 접근 권한을 다시 확인하세요.",
                )
                .into();
            return;
        }
        let verified = ui
            .github
            .review
            .as_ref()
            .unwrap()
            .verified
            .as_ref()
            .unwrap();
        if let Err(err) = verified.apply(&mut config) {
            ui.message = err;
            return;
        }
    } else {
        let targets: Vec<_> = ui
            .target
            .text
            .split(',')
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect();
        let Some(first) = targets.first() else {
            ui.message = ui
                .tr(
                    "Choose a repository in step 2.",
                    "2단계에서 저장소를 선택하세요.",
                )
                .into();
            return;
        };
        let g = &mut config.github;
        g.scope = if first.contains('/') || targets.len() > 1 {
            Scope::Repo
        } else {
            Scope::Org
        };
        g.target = first.clone();
        g.repositories = if g.scope == Scope::Repo {
            targets
        } else {
            vec![]
        };
        g.weights.retain(|k, _| g.repositories.contains(k));
        g.auth_mode = minirunner_core::config::AuthMode::Pat;
        g.fixed = None;
        g.key_slot.clear();
        g.device_app = None;
        g.device_public = false;
        g.app_id.clear();
        g.installation_id.clear();
        g.app_organization = None;
        config.router.pool_standby = false;
        config.router.free_pool = (ui.github.pool && !ui.hybrid).then(Default::default);
    }
    let (Ok(slots), Ok(memory)) = (
        ui.slots.text.trim().parse::<u32>(),
        ui.memory.text.trim().parse::<u32>(),
    ) else {
        ui.adjust_limits = true;
        ui.message = ui
            .tr(
                "Enter whole numbers for slots and memory.",
                "슬롯과 메모리는 정수로 입력하세요.",
            )
            .into();
        return;
    };
    minirunner_core::connect::set_limits(&mut config.runners, slots, memory);
    if let Err(error) = config.validate() {
        ui.adjust_limits = true;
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
    setup_result(ui, result)
}

fn setup_result(ui: &mut Ui, result: Result<Snapshot, String>) {
    match result {
        Ok(saved) => {
            ui.mode = modes::Selection::from_config(&saved.config);
            ui.pat = TextEdit::new("").secure();
            ui.policy = saved.config.router.clone();
            ui.routing = routing::Fields::new(&ui.policy);
            ui.github = github_setup::Setup::from_config(&saved.config);
            ui.page = 0;
            ui.snapshot = Some(saved);
            ui.wizard = false;
            workflow::switch(ui, false);
            workflow::select(ui, 0);
            ui.message.clear();
        }
        Err(err) => {
            ui.adjust_limits = true;
            ui.message = err;
        }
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
            label: if korean {
                "대시보드 종료"
            } else {
                "Quit Dashboard"
            }
            .into(),
            enabled: true,
        },
    ]
}

#[cfg(any(debug_assertions, test))]
pub mod preview;
