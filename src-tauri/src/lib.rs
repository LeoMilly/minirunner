//! Tauri v2 shell around `minirunner-core`.
//! Closing the dashboard destroys the WebView. The tray and Tokio supervisor keep running.
//! Quit pushes `free_slots: 0` before the process exits.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use minirunner_core::cache::scan_cache_dir;
use minirunner_core::config::{
    default_config_path, default_work_root, AuthMode, Config, ConfigError, OsMode,
};
use minirunner_core::engine::{Engine, Snapshot, TickInput};
use minirunner_core::github::{
    exchange_installation_token, mint_app_jwt, BillingUsage, GithubApi, GithubClient,
    GithubEndpoint, JitRequest, ReqwestTransport,
};
use minirunner_core::monitor::{disk_usage_gb, LiveProbe, PressureLevel, Sample};
use minirunner_core::router::{PublishReason, RouterPayload, SyncRecord};
use minirunner_core::runner::{runner_labels, CommandSpawner, JitQueue, WorkerOs, WorkerState};
use minirunner_core::secrets::{system_secret_store, SecretStore, ACCOUNT_APP_KEY, ACCOUNT_PAT};
use minirunner_core::timeutil::{now_unix, year_month};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};

type Fleet = Engine<CommandSpawner, JitQueue>;

mod i18n;

#[macro_use]
mod commands_setup;

use commands_setup::{
    check_environment, detect_github_installation, install_colima, launch_agent_status,
    set_launch_agent,
    start_github_manifest_flow, test_github_connection,
};

struct CachedToken {
    value: String,
    expires: u64,
}

struct TrayText {
    status: MenuItem<Wry>,
    resources: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

struct AppState {
    engine: Arc<Mutex<Fleet>>,
    secrets: Arc<Mutex<Box<dyn SecretStore>>>,
    token: Arc<Mutex<Option<CachedToken>>>,
    ui: Arc<Mutex<Option<TrayText>>>,
    locale: Arc<Mutex<String>>,
    config_path: PathBuf,
    quitting: Arc<AtomicBool>,
}

static CLOSING_WINDOW: AtomicBool = AtomicBool::new(false);

pub fn run() {
    let state = build_state();
    tauri::Builder::default()
        .manage(state)
        .on_window_event(|_window, event| {
            if let WindowEvent::CloseRequested { .. } = event {
                CLOSING_WINDOW.store(true, Ordering::SeqCst);
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            save_config,
            set_secret,
            delete_secret,
            pause,
            resume,
            emergency_drain,
            sync_now,
            restart_worker,
            evict_cache,
            cleanup_cache,
            launch_agent_status,
            set_launch_agent,
            check_environment,
            install_colima,
            start_github_manifest_flow,
            detect_github_installation,
            test_github_connection,
            set_ui_locale
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            install_tray(app.handle())?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                supervisor(handle).await;
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build MiniRunner")
        .run(|app, event| {
            if let RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_some() {
                    return;
                }
                api.prevent_exit();
                if CLOSING_WINDOW.swap(false, Ordering::SeqCst) {
                    return;
                }
                begin_quit(app.clone());
            }
        });
}

fn build_state() -> AppState {
    let config_path = default_config_path();
    let (config, startup_error) = load_config(&config_path);
    let secrets = system_secret_store();
    let pat = secrets
        .get(ACCOUNT_PAT)
        .ok()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .is_some();
    let app_key = secrets
        .get(ACCOUNT_APP_KEY)
        .ok()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .is_some();
    let mut engine = Engine::new(
        config,
        CommandSpawner::default(),
        JitQueue::default(),
        default_work_root(),
    )
    .expect("default MiniRunner config and work directory");
    engine.set_credential_flags(pat, app_key);
    if let Some(message) = startup_error {
        engine.note_publish_failure(message);
    }
    AppState {
        engine: Arc::new(Mutex::new(engine)),
        secrets: Arc::new(Mutex::new(secrets)),
        token: Arc::new(Mutex::new(None)),
        ui: Arc::new(Mutex::new(None)),
        locale: Arc::new(Mutex::new(i18n::load_locale())),
        config_path,
        quitting: Arc::new(AtomicBool::new(false)),
    }
}

fn load_config(path: &std::path::Path) -> (Config, Option<String>) {
    match Config::load_path(path) {
        Ok(config) => (config, None),
        Err(ConfigError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            match Config::load_or_default(path) {
                Ok(config) => (config, None),
                Err(err) => (Config::default(), Some(err.to_string())),
            }
        }
        Err(err) => (Config::default(), Some(err.to_string())),
    }
}

fn current_locale(app: &AppHandle) -> String {
    app.state::<AppState>()
        .locale
        .lock()
        .map(|value| value.clone())
        .unwrap_or_else(|_| "en".to_string())
}

fn install_tray(app: &AppHandle) -> tauri::Result<()> {
    let copy = i18n::tray_copy(&current_locale(app), "0/0", 0, 0.0, 0.0, 0.0);
    let status = MenuItem::with_id(app, "status", copy.workers, false, None::<&str>)?;
    let resources = MenuItem::with_id(app, "resources", copy.resources, false, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", copy.pause, true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", copy.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", copy.quit, true, None::<&str>)?;
    let sep_a = PredefinedMenuItem::separator(app)?;
    let sep_b = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&status, &resources, &sep_a, &pause, &open, &sep_b, &quit],
    )?;
    let icon = tray_icon();
    let builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .icon(icon)
        .tooltip("MiniRunner")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_dashboard(app),
            "pause" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    toggle_pause(app).await;
                });
            }
            "quit" => begin_quit(app.clone()),
            _ => {}
        });
    #[cfg(target_os = "macos")]
    let builder = builder.icon_as_template(true).title("0/2");
    let _tray = builder.build(app)?;
    if let Ok(mut ui) = app.state::<AppState>().ui.lock() {
        *ui = Some(TrayText {
            status,
            resources,
            pause,
            open,
            quit,
        });
    }
    Ok(())
}

fn tray_icon() -> tauri::image::Image<'static> {
    let bytes = include_bytes!("../icons/tray-template.rgba");
    tauri::image::Image::new(bytes, 22, 22)
}

fn open_dashboard(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    if let Err(err) = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("MiniRunner")
        .inner_size(1120.0, 780.0)
        .min_inner_size(880.0, 640.0)
        .build()
    {
        eprintln!("open dashboard: {err}");
    }
}

fn begin_quit(app: AppHandle) {
    let quitting = app.state::<AppState>().quitting.clone();
    if quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let payload = match app.state::<AppState>().engine.lock() {
            Ok(engine) => engine.offline_payload(now_unix()),
            Err(_) => {
                app.exit(0);
                return;
            }
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            publish(&app, payload, PublishReason::Offline),
        )
        .await;
        app.exit(0);
    });
}

fn with_fleet<T>(app: &AppHandle, body: impl FnOnce(&mut Fleet) -> T) -> Result<T, String> {
    let fleet = app.state::<AppState>().engine.clone();
    let mut fleet = fleet.lock().map_err(|err| err.to_string())?;
    Ok(body(&mut fleet))
}

pub(crate) fn clear_cached_token(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut cache) = state.token.lock() {
            *cache = None;
        }
    }
}

fn refresh_flags(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let secrets = state.secrets.clone();
    let engine = state.engine.clone();
    drop(state);
    let pat = secrets
        .lock()
        .ok()
        .and_then(|store| store.get(ACCOUNT_PAT).ok())
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .is_some();
    let app_key = secrets
        .lock()
        .ok()
        .and_then(|store| store.get(ACCOUNT_APP_KEY).ok())
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .is_some();
    match engine.lock() {
        Ok(mut engine) => engine.set_credential_flags(pat, app_key),
        Err(_) => {}
    };
}

fn emit_snapshot(app: &AppHandle) {
    let Ok(snapshot) = with_fleet(app, |engine| engine.snapshot()) else {
        return;
    };
    let _ = app.emit("snapshot", &snapshot);
    refresh_tray(app, &snapshot);
}

fn refresh_tray(app: &AppHandle, snapshot: &Snapshot) {
    let running = snapshot.active_slots + snapshot.idle_slots;
    let title = format!("{running}/{}", snapshot.max_concurrent);
    let copy = i18n::tray_copy(
        &current_locale(app),
        &title,
        snapshot.free_slots,
        snapshot.cpu_percent,
        snapshot.mem_used_percent,
        snapshot.disk_free_gb,
    );
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_title(Some(title));
        let _ = tray.set_tooltip(Some(copy.tooltip));
    }
    let ui = app.state::<AppState>().ui.clone();
    let Ok(ui) = ui.lock() else {
        return;
    };
    let Some(ui) = ui.as_ref() else {
        return;
    };
    let _ = ui.status.set_text(copy.workers);
    let _ = ui.resources.set_text(copy.resources);
    let label = if snapshot.manual_pause || snapshot.draining {
        copy.resume
    } else {
        copy.pause
    };
    let _ = ui.pause.set_text(label);
    let _ = ui.open.set_text(copy.open);
    let _ = ui.quit.set_text(copy.quit);
}

async fn toggle_pause(app: AppHandle) {
    let Ok(decision) = with_fleet(&app, |engine| {
        let snapshot = engine.snapshot();
        if snapshot.manual_pause || snapshot.draining {
            engine.resume();
        } else {
            engine.pause();
        }
        engine.sync_payload(now_unix())
    }) else {
        return;
    };
    publish(&app, decision.0, decision.1).await;
    emit_snapshot(&app);
}

async fn publish(app: &AppHandle, payload: RouterPayload, reason: PublishReason) {
    let config = match with_fleet(app, |engine| engine.config().clone()) {
        Ok(config) => config,
        Err(err) => return record_failure(app, &payload, reason, err),
    };
    let variable = config.router.state_variable.clone();
    let json = payload.to_json();
    let detail = match access_token(app, &config).await {
        Ok(token) => match github_client(token, &config) {
            Ok(client) => match client.upsert_variable(&variable, &json).await {
                Ok(outcome) => Ok(outcome.as_str().to_string()),
                Err(err) => Err(err.to_string()),
            },
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };
    let recorded = with_fleet(app, |engine| match &detail {
        Ok(detail) => {
            engine.note_publish_success(payload.clone(), payload.updated_at);
            engine.record_sync(SyncRecord {
                at_unix: payload.updated_at,
                reason: reason.as_str().into(),
                ok: true,
                detail: detail.clone(),
                free_slots: payload.free_slots,
                overflow_label: payload.overflow_label.clone(),
                payload_json: json,
            });
        }
        Err(err) => {
            engine.note_publish_failure(err.clone());
            engine.record_sync(SyncRecord {
                at_unix: payload.updated_at,
                reason: reason.as_str().into(),
                ok: false,
                detail: err.clone(),
                free_slots: payload.free_slots,
                overflow_label: payload.overflow_label.clone(),
                payload_json: json,
            });
        }
    });
    if recorded.is_err() {
        return;
    }
}

fn record_failure(app: &AppHandle, payload: &RouterPayload, reason: PublishReason, detail: String) {
    let _ = with_fleet(app, |engine| {
        engine.note_publish_failure(detail.clone());
        engine.record_sync(SyncRecord {
            at_unix: payload.updated_at,
            reason: reason.as_str().into(),
            ok: false,
            detail,
            free_slots: payload.free_slots,
            overflow_label: payload.overflow_label.clone(),
            payload_json: payload.to_json(),
        });
    });
}

async fn access_token(app: &AppHandle, config: &Config) -> Result<String, String> {
    let now = now_unix();
    if let Ok(cache) = app.state::<AppState>().token.lock() {
        if let Some(cached) = cache.as_ref() {
            if cached.expires > now.saturating_add(60) {
                return Ok(cached.value.clone());
            }
        }
    }
    let token = match config.github.auth_mode {
        AuthMode::Pat => app
            .state::<AppState>()
            .secrets
            .lock()
            .map_err(|err| err.to_string())?
            .get(ACCOUNT_PAT)
            .map_err(|err| err.to_string())?
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| "GitHub PAT is not in the Keychain".to_string())?,
        AuthMode::GithubApp => {
            if config.github.app_id.trim().is_empty()
                || config.github.installation_id.trim().is_empty()
            {
                return Err("GitHub App id and installation id are required".into());
            }
            let key = app
                .state::<AppState>()
                .secrets
                .lock()
                .map_err(|err| err.to_string())?
                .get(ACCOUNT_APP_KEY)
                .map_err(|err| err.to_string())?
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| "GitHub App private key is not in the Keychain".to_string())?;
            let jwt =
                mint_app_jwt(&config.github.app_id, &key, now).map_err(|err| err.to_string())?;
            let transport = ReqwestTransport::new("app-jwt").map_err(|err| err.to_string())?;
            let (token, expires) =
                exchange_installation_token(&transport, &config.github.installation_id, &jwt)
                    .await
                    .map_err(|err| err.to_string())?;
            store_token(app, token.clone(), expires);
            return Ok(token);
        }
    };
    store_token(app, token.clone(), now.saturating_add(50 * 60));
    Ok(token)
}

fn store_token(app: &AppHandle, value: String, expires: u64) {
    if let Ok(mut cache) = app.state::<AppState>().token.lock() {
        *cache = Some(CachedToken { value, expires });
    }
}

fn github_client(token: String, config: &Config) -> Result<GithubClient<ReqwestTransport>, String> {
    let transport = ReqwestTransport::new(token).map_err(|err| err.to_string())?;
    Ok(GithubClient::new(
        transport,
        GithubEndpoint::new(config.github.scope, config.github.target.clone()),
        config.github.included_minutes as f64,
    ))
}

async fn supervisor(app: AppHandle) {
    let disk_path = match with_fleet(&app, |engine| engine.config().cache_root()) {
        Ok(root) => {
            let _ = std::fs::create_dir_all(&root);
            if root.exists() {
                root
            } else {
                PathBuf::from("/")
            }
        }
        Err(_) => return,
    };
    let mut probe = LiveProbe::new(disk_path);
    let mut last_billing = 0u64;
    let mut last_jobs = 0u64;
    let mut last_cache = 0u64;
    loop {
        if app.state::<AppState>().quitting.load(Ordering::SeqCst) {
            break;
        }
        let interval = with_fleet(&app, |engine| {
            engine.config().scaling.poll_interval_sec.max(1)
        })
        .unwrap_or(10);
        let now = now_unix();
        let sample = probe.sample(now);
        refresh_flags(&app);
        if now.saturating_sub(last_billing) >= 600 {
            refresh_billing(&app).await;
            last_billing = now;
        }
        if now.saturating_sub(last_jobs) >= 60 {
            refresh_jobs(&app).await;
            last_jobs = now;
        }
        if now.saturating_sub(last_cache) >= 60 {
            refresh_cache(&app, sample.disk_free_gb).await;
            last_cache = now;
        }
        prefetch_jit(&app).await;
        let publish_plan = match with_fleet(&app, |engine| {
            engine
                .tick(TickInput {
                    now,
                    sample,
                    events: Vec::new(),
                })
                .publish
        }) {
            Ok(plan) => plan,
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(interval)).await;
                continue;
            }
        };
        if let Some((payload, reason)) = publish_plan {
            publish(&app, payload, reason).await;
        }
        emit_snapshot(&app);
        tokio::time::sleep(Duration::from_secs(interval)).await;
    }
}

async fn refresh_billing(app: &AppHandle) {
    let config = match with_fleet(app, |engine| engine.config().clone()) {
        Ok(config) => config,
        Err(_) => return,
    };
    let Ok(token) = access_token(app, &config).await else {
        return;
    };
    let Ok(client) = github_client(token, &config) else {
        return;
    };
    let (year, month) = year_month(now_unix());
    let usage = client
        .billing_usage(year, month)
        .await
        .unwrap_or_else(|err| BillingUsage::Unavailable {
            reason: err.to_string(),
        });
    let _ = with_fleet(app, |engine| engine.set_billing(usage));
}

async fn refresh_jobs(app: &AppHandle) {
    let config = match with_fleet(app, |engine| engine.config().clone()) {
        Ok(config) => config,
        Err(_) => return,
    };
    let Ok(token) = access_token(app, &config).await else {
        return;
    };
    let Ok(client) = github_client(token, &config) else {
        return;
    };
    let jobs = client.list_recent_jobs().await.unwrap_or_default();
    let _ = with_fleet(app, |engine| engine.ingest_remote_jobs(&jobs, now_unix()));
}

async fn refresh_cache(app: &AppHandle, disk_free_gb: f64) {
    let Ok((root, prefixes)) = with_fleet(app, |engine| {
        let root = engine.config().cache_root();
        let busy = engine
            .workers()
            .iter()
            .any(|worker| matches!(worker.state, WorkerState::Busy | WorkerState::Draining));
        let prefixes = if busy { vec![root.clone()] } else { Vec::new() };
        (root, prefixes)
    }) else {
        return;
    };
    let _ = std::fs::create_dir_all(&root);
    let scanned = scan_cache_dir(&root, &prefixes);
    let Ok(records) = scanned else {
        return;
    };
    let disk = if disk_free_gb > 0.0 {
        disk_free_gb
    } else {
        disk_usage_gb(&root).map(|(free, _)| free).unwrap_or(1024.0)
    };
    let _ = with_fleet(app, |engine| {
        engine.replace_cache_records(records);
        if let Err(err) = engine.lru_cleanup(disk, now_unix()) {
            engine.note_publish_failure(err.to_string());
        }
    });
}

async fn prefetch_jit(app: &AppHandle) {
    let Ok((config, queued, kinds)) = with_fleet(app, |engine| {
        let kinds = match engine.config().runners.os_mode {
            OsMode::Linux => vec![WorkerOs::Linux, WorkerOs::Linux],
            OsMode::Macos => vec![WorkerOs::Macos, WorkerOs::Macos],
            OsMode::Both => vec![WorkerOs::Linux, WorkerOs::Macos],
        };
        (engine.config().clone(), engine.queued_jit(), kinds)
    }) else {
        return;
    };
    if queued >= 2 {
        return;
    }
    let Ok(token) = access_token(app, &config).await else {
        return;
    };
    let Ok(client) = github_client(token, &config) else {
        return;
    };
    for (index, os) in kinds.into_iter().take(2 - queued).enumerate() {
        let request = JitRequest {
            name: format!("minirunner-{}-{index}", now_unix()),
            labels: runner_labels(&config.local_label(), os),
            runner_group_id: 1,
            work_folder: "_work".into(),
        };
        match client.generate_jitconfig(&request).await {
            Ok(jit) => {
                let _ = with_fleet(app, |engine| engine.push_jit(jit.encoded_jit_config));
            }
            Err(err) => {
                let _ = with_fleet(app, |engine| {
                    engine.note_publish_failure(format!("jit config: {err}"));
                });
                break;
            }
        }
    }
}

#[tauri::command]
fn set_ui_locale(app: AppHandle, locale: String) -> Result<(), String> {
    let locale = i18n::known_locale(&locale).unwrap_or("en").to_string();
    if let Some(parent) = i18n::locale_path().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(i18n::locale_path(), &locale);
    if let Ok(mut stored) = app.state::<AppState>().locale.lock() {
        *stored = locale;
    }
    if let Ok(snapshot) = with_fleet(&app, |engine| engine.snapshot()) {
        refresh_tray(&app, &snapshot);
    }
    Ok(())
}

#[tauri::command]
fn snapshot(app: AppHandle) -> Result<Snapshot, String> {
    with_fleet(&app, |engine| engine.snapshot())
}

pub(crate) async fn persist_config(app: &AppHandle, config: Config) -> Result<Snapshot, String> {
    config.validate().map_err(|err| err.to_string())?;
    let held_gb = with_fleet(app, |engine| {
        engine.workers().len() as f64 * f64::from(engine.config().runners.container_memory_gb)
    })?;
    let reading = minirunner_core::monitor::memory_reading();
    if let Some(message) =
        minirunner_core::config::memory_budget_error(&config, reading.available_gb, held_gb)
    {
        return Err(message);
    }
    let path = app.state::<AppState>().config_path.clone();
    config.save_to_path(&path).map_err(|err| err.to_string())?;
    let planned = with_fleet(app, |engine| {
        engine.apply_config(config).map_err(|err| err.to_string())?;
        Ok::<_, String>(engine.sync_payload(now_unix()))
    })??;
    publish(app, planned.0, planned.1).await;
    with_fleet(app, |engine| engine.snapshot())
}

#[tauri::command]
async fn save_config(app: AppHandle, config: Config) -> Result<Snapshot, String> {
    persist_config(&app, config).await
}

#[tauri::command]
fn set_secret(app: AppHandle, account: String, value: String) -> Result<Snapshot, String> {
    ensure_account(&account)?;
    app.state::<AppState>()
        .secrets
        .lock()
        .map_err(|err| err.to_string())?
        .set(&account, &value)
        .map_err(|err| err.to_string())?;
    if let Ok(mut cache) = app.state::<AppState>().token.lock() {
        *cache = None;
    }
    refresh_flags(&app);
    with_fleet(&app, |engine| engine.snapshot())
}

#[tauri::command]
fn delete_secret(app: AppHandle, account: String) -> Result<Snapshot, String> {
    ensure_account(&account)?;
    app.state::<AppState>()
        .secrets
        .lock()
        .map_err(|err| err.to_string())?
        .delete(&account)
        .map_err(|err| err.to_string())?;
    if let Ok(mut cache) = app.state::<AppState>().token.lock() {
        *cache = None;
    }
    refresh_flags(&app);
    with_fleet(&app, |engine| engine.snapshot())
}

fn ensure_account(account: &str) -> Result<(), String> {
    if account == ACCOUNT_PAT || account == ACCOUNT_APP_KEY {
        Ok(())
    } else {
        Err("unknown Keychain account".into())
    }
}

#[tauri::command]
async fn pause(app: AppHandle) -> Result<Snapshot, String> {
    let planned = with_fleet(&app, |engine| {
        engine.pause();
        engine.sync_payload(now_unix())
    })?;
    publish(&app, planned.0, planned.1).await;
    with_fleet(&app, |engine| engine.snapshot())
}

#[tauri::command]
async fn resume(app: AppHandle) -> Result<Snapshot, String> {
    let planned = with_fleet(&app, |engine| {
        engine.resume();
        engine.sync_payload(now_unix())
    })?;
    publish(&app, planned.0, planned.1).await;
    with_fleet(&app, |engine| engine.snapshot())
}

#[tauri::command]
async fn emergency_drain(app: AppHandle) -> Result<Snapshot, String> {
    let planned = with_fleet(&app, |engine| {
        engine.emergency_drain();
        let now = now_unix();
        let current = engine.snapshot();
        if current.disk_total_gb > 0.0 {
            let _ = engine.tick(TickInput {
                now,
                sample: Sample {
                    cpu_percent: current.cpu_percent,
                    mem_pressure: match current.mem_pressure.as_str() {
                        "warn" => PressureLevel::Warn,
                        "critical" => PressureLevel::Critical,
                        _ => PressureLevel::Normal,
                    },
                    mem_used_percent: current.mem_used_percent,
                    available_memory_gb: 0.0,
                    disk_free_gb: current.disk_free_gb,
                    disk_total_gb: current.disk_total_gb,
                    user_active: current.user_active,
                    at_unix: now,
                },
                events: Vec::new(),
            });
        }
        engine.sync_payload(now)
    })?;
    publish(&app, planned.0, planned.1).await;
    with_fleet(&app, |engine| engine.snapshot())
}

#[tauri::command]
async fn sync_now(app: AppHandle) -> Result<Snapshot, String> {
    let planned = with_fleet(&app, |engine| engine.sync_payload(now_unix()))?;
    publish(&app, planned.0, planned.1).await;
    with_fleet(&app, |engine| engine.snapshot())
}

#[tauri::command]
fn restart_worker(app: AppHandle, id: String) -> Result<Snapshot, String> {
    with_fleet(&app, |engine| {
        engine
            .restart_worker(&id, now_unix())
            .map_err(|err| err.to_string())?;
        engine.request_sync();
        Ok(engine.snapshot())
    })?
}

#[tauri::command]
fn evict_cache(app: AppHandle, paths: Vec<String>) -> Result<Snapshot, String> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    with_fleet(&app, |engine| {
        engine.evict_paths(&paths).map_err(|err| err.to_string())?;
        Ok(engine.snapshot())
    })?
}

#[tauri::command]
fn cleanup_cache(app: AppHandle) -> Result<Snapshot, String> {
    with_fleet(&app, |engine| {
        let root = engine.config().cache_root();
        let disk = disk_usage_gb(&root)
            .map(|(free, _)| free)
            .filter(|free| *free > 0.0)
            .unwrap_or(1024.0);
        engine
            .lru_cleanup(disk, now_unix())
            .map_err(|err| err.to_string())?;
        Ok(engine.snapshot())
    })?
}
