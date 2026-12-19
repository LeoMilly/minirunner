//! First-run commands: LaunchAgent, environment check, and the GitHub App
//! manifest callback. Linux builds compile the same commands and return a
//! clear unsupported LaunchAgent status instead of calling launchctl.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use minirunner_core::config::{parse_scope, AuthMode, Config};
use minirunner_core::connect::{
    assess_connection, assess_environment, colima_vm_size, runners_probe_url, visibility_url,
    ConnectionEvidence, ConnectionReport, EnvironmentProbe, EnvironmentReport,
};
use minirunner_core::runner::resolve_tool;
use minirunner_core::engine::Snapshot;
use minirunner_core::github::{
    exchange_installation_token, mint_app_jwt, variables_collection_url, HttpRequest,
    HttpTransport, ReqwestTransport,
};
use minirunner_core::launchd::LaunchAgentStatus;
#[cfg(target_os = "macos")]
use minirunner_core::launchd::{
    current_uid, current_user_plist_path, gui_domain, render_plist, resolve_program,
    service_target, LABEL,
};
use minirunner_core::manifest::{
    apply_created_app, apply_installation, callback_error_html, callback_ok_html,
    exchange_manifest_code, generate_state, http_response, install_url, parse_installations,
    prepare_manifest, route_request, select_installation, setup_page_html, states_match,
    CreatedApp, LocalRoute, MANIFEST_TIMEOUT_SECS,
};
use minirunner_core::monitor::{disk_usage_gb, memory_reading};
use minirunner_core::secrets::{ACCOUNT_APP_KEY, ACCOUNT_PAT};
use minirunner_core::timeutil::now_unix;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{clear_cached_token, persist_config, refresh_flags, with_fleet, AppState};

#[derive(Clone, Serialize)]
struct ManifestProgress {
    stage: String,
    detail: String,
}

#[derive(Clone, Serialize)]
pub struct ManifestFlowResult {
    pub app_id: String,
    pub slug: String,
    pub html_url: String,
    pub install_url: String,
    pub pem_stored: bool,
    pub snapshot: Snapshot,
}

#[derive(Clone, Serialize)]
pub struct InstallationDetection {
    pub installation_id: String,
    pub account_login: String,
    pub target_type: String,
    pub exact: bool,
    pub snapshot: Snapshot,
}

fn emit_progress(app: &AppHandle, stage: &str, detail: &str) {
    let _ = app.emit(
        "manifest-progress",
        ManifestProgress {
            stage: stage.into(),
            detail: detail.into(),
        },
    );
}

fn read_secret(app: &AppHandle, account: &str) -> Result<Option<String>, String> {
    app.state::<AppState>()
        .secrets
        .lock()
        .map_err(|err| err.to_string())?
        .get(account)
        .map_err(|err| err.to_string())
}

fn store_secret(app: &AppHandle, account: &str, value: &str) -> Result<(), String> {
    app.state::<AppState>()
        .secrets
        .lock()
        .map_err(|err| err.to_string())?
        .set(account, value)
        .map_err(|err| err.to_string())?;
    clear_cached_token(app);
    refresh_flags(app);
    Ok(())
}

#[tauri::command]
pub fn launch_agent_status() -> LaunchAgentStatus {
    #[cfg(target_os = "macos")]
    {
        macos_launch_agent_status()
    }
    #[cfg(not(target_os = "macos"))]
    {
        LaunchAgentStatus::unsupported()
    }
}

#[tauri::command]
pub fn set_launch_agent(enabled: bool) -> Result<LaunchAgentStatus, String> {
    #[cfg(target_os = "macos")]
    {
        set_launch_agent_macos(enabled)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut status = LaunchAgentStatus::unsupported();
        status.detail = if enabled {
            "LaunchAgent KeepAlive is available on macOS. This system cannot load it.".into()
        } else {
            "LaunchAgent KeepAlive is available on macOS. There is no plist to remove here.".into()
        };
        Ok(status)
    }
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_status() -> LaunchAgentStatus {
    let path = current_user_plist_path().unwrap_or_default();
    let present = path.is_file();
    let target = service_target(current_uid());
    let loaded = launchctl(&["print", &target])
        .map(|output| output.status.success())
        .unwrap_or(false);
    let detail = if loaded {
        "KeepAlive is loaded and will relaunch MiniRunner.".into()
    } else if present {
        "The plist is installed, but launchctl has not loaded it.".into()
    } else {
        "Auto-restart is off.".into()
    };
    LaunchAgentStatus {
        supported: true,
        plist_present: present,
        loaded,
        label: LABEL.into(),
        plist_path: path.display().to_string(),
        detail,
    }
}

#[cfg(target_os = "macos")]
fn set_launch_agent_macos(enabled: bool) -> Result<LaunchAgentStatus, String> {
    let path = current_user_plist_path().map_err(|err| err.to_string())?;
    let uid = current_uid();
    bootout_ignore(uid);
    if enabled {
        let current = std::env::current_exe().ok();
        let program = resolve_program(current.as_deref());
        let xml = render_plist(&program).map_err(|err| err.to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::write(&path, xml).map_err(|err| err.to_string())?;
        let domain = gui_domain(uid);
        let plist = path.display().to_string();
        let output = launchctl(&["bootstrap", &domain, &plist])?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(format!(
                "launchctl bootstrap failed: {}{}",
                stderr.trim(),
                stdout.trim()
            ));
        }
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|err| err.to_string())?;
    }
    Ok(macos_launch_agent_status())
}

#[cfg(target_os = "macos")]
fn bootout_ignore(uid: u32) {
    let target = service_target(uid);
    let _ = launchctl(&["bootout", &target]);
}

#[cfg(target_os = "macos")]
fn launchctl(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("launchctl")
        .args(args)
        .output()
        .map_err(|err| format!("launchctl: {err}"))
}

#[tauri::command]
pub async fn check_environment(app: AppHandle) -> Result<EnvironmentReport, String> {
    let root = with_fleet(&app, |engine| engine.config().cache_root())?;
    tokio::task::spawn_blocking(move || collect_environment(root))
        .await
        .map_err(|err| err.to_string())
}

fn collect_environment(root: PathBuf) -> EnvironmentReport {
    let (os_name, os_version) = host_os();
    let (disk_free_gb, disk_total_gb) = disk_usage_gb(&root).unwrap_or((0.0, 0.0));
    let docker = resolve_tool("docker");
    let colima = resolve_tool("colima");
    let docker_version = command_line(&docker, &["--version"]);
    let docker_installed = docker_version.is_some() || command_succeeds(&docker, &["--version"]);
    let docker_running = command_succeeds(&docker, &["info"]);
    let orbstack_installed = std::path::Path::new("/Applications/OrbStack.app").exists()
        || command_succeeds("orb", &["version"]);
    let context = command_line(&docker, &["context", "show"]);
    let orbstack_running =
        command_succeeds("orbctl", &["status"]) || context.as_deref() == Some("orbstack");
    let colima_installed = command_succeeds(&colima, &["version"]);
    let colima_running = command_succeeds(&colima, &["status"]);
    let docker_detail = if docker_running {
        match docker_version {
            Some(version) => format!("{version} is running"),
            None => "Docker is running".into(),
        }
    } else if docker_installed {
        "Docker is installed but not running".into()
    } else {
        String::new()
    };
    let orbstack_detail = if orbstack_running {
        "OrbStack is running".into()
    } else if orbstack_installed {
        "OrbStack is installed but not running".into()
    } else {
        String::new()
    };
    let colima_detail = if colima_running {
        "Colima is running".into()
    } else if colima_installed {
        "Colima is installed but not running".into()
    } else {
        String::new()
    };
    assess_environment(&EnvironmentProbe {
        os_name,
        os_version,
        ram_gb: memory_reading().total_gb,
        available_ram_gb: memory_reading().available_gb,
        disk_free_gb,
        disk_total_gb,
        docker_installed,
        docker_running,
        docker_detail,
        orbstack_installed,
        orbstack_running,
        orbstack_detail,
        colima_installed,
        colima_running,
        colima_detail,
    })
}

#[derive(Serialize)]
pub struct ColimaSetupResult {
    pub ok: bool,
    pub detail: String,
    pub log: String,
    pub environment: EnvironmentReport,
}

#[tauri::command]
pub async fn install_colima(app: AppHandle) -> Result<ColimaSetupResult, String> {
    let root = with_fleet(&app, |engine| engine.config().cache_root())?;
    tokio::task::spawn_blocking(move || install_colima_blocking(root))
        .await
        .map_err(|err| err.to_string())?
}

fn install_colima_blocking(root: PathBuf) -> Result<ColimaSetupResult, String> {
    if !cfg!(target_os = "macos") {
        return Err("Colima setup runs on macOS.".into());
    }
    let mut log = String::new();
    let brew = resolve_tool("brew");
    if !command_succeeds(&brew, &["--version"]) {
        return Err("Homebrew is not installed. Install Homebrew, then install Colima again.".into());
    }
    let colima = resolve_tool("colima");
    let docker = resolve_tool("docker");
    let needs_packages =
        !command_succeeds(&colima, &["version"]) || !command_succeeds(&docker, &["--version"]);
    if needs_packages {
        let output = run_logged(
            &brew,
            &["install", "colima", "docker", "docker-compose"],
            &mut log,
        )?;
        if !output {
            return Ok(ColimaSetupResult {
                ok: false,
                detail: "Homebrew could not install Colima.".into(),
                log,
                environment: collect_environment(root),
            });
        }
    }
    let colima = resolve_tool("colima");
    if !command_succeeds(&colima, &["status"]) {
        let reading = memory_reading();
        let (cpus, memory) = colima_vm_size(reading.total_gb, reading.available_gb);
        let cpu = cpus.to_string();
        let mem = memory.to_string();
        let started = run_logged(
            &colima,
            &[
                "start",
                "--vm-type",
                "vz",
                "--vz-rosetta",
                "--cpu",
                &cpu,
                "--memory",
                &mem,
            ],
            &mut log,
        )?;
        if !started {
            return Ok(ColimaSetupResult {
                ok: false,
                detail: "Colima did not start.".into(),
                log,
                environment: collect_environment(root),
            });
        }
    }
    let docker = resolve_tool("docker");
    let _ = run_logged(&docker, &["context", "use", "colima"], &mut log);
    let environment = collect_environment(root);
    let ok = environment
        .cards
        .iter()
        .any(|card| card.id == "colima" && card.health == "ok");
    Ok(ColimaSetupResult {
        ok,
        detail: if ok {
            "Colima is running.".into()
        } else {
            "Colima is installed, but the environment check did not see it running.".into()
        },
        log,
        environment,
    })
}

fn run_logged(program: &str, args: &[&str], log: &mut String) -> Result<bool, String> {
    log.push_str(&format!("$ {program} {}\n", args.join(" ")));
    let output = Command::new(program)
        .args(args)
        .env("PATH", tool_path())
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .output()
        .map_err(|err| format!("{program}: {err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.trim().is_empty() {
        log.push_str(stdout.trim());
        log.push('\n');
    }
    if !stderr.trim().is_empty() {
        log.push_str(stderr.trim());
        log.push('\n');
    }
    Ok(output.status.success())
}

fn tool_path() -> String {
    let current = std::env::var("PATH").unwrap_or_default();
    format!("/opt/homebrew/bin:/usr/local/bin:{current}")
}

fn host_os() -> (String, String) {
    if cfg!(target_os = "macos") {
        (
            "macos".into(),
            command_line("sw_vers", &["-productVersion"]).unwrap_or_else(|| "unknown".into()),
        )
    } else if cfg!(target_os = "linux") {
        (
            "linux".into(),
            command_line("uname", &["-r"]).unwrap_or_else(|| "unknown".into()),
        )
    } else {
        ("other".into(), "unknown".into())
    }
}

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn command_line(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

#[tauri::command]
pub async fn start_github_manifest_flow(
    app: AppHandle,
    scope: String,
    target: String,
) -> Result<ManifestFlowResult, String> {
    let scope = parse_scope(&scope).map_err(|err| err.to_string())?;
    let target = target.trim().to_string();
    let state = generate_state().map_err(|err| err.to_string())?;
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|err| format!("callback server: {err}"))?;
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    let prepared = prepare_manifest(scope, &target, port, &state).map_err(|err| err.to_string())?;
    let start_html = prepared.start_html.clone();
    let expected = state.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("minirunner-manifest".into())
        .spawn(move || serve_manifest(listener, start_html, expected, tx))
        .map_err(|err| err.to_string())?;
    let start_url = format!("http://127.0.0.1:{port}/start");
    emit_progress(
        &app,
        "opening",
        &format!("Opening {start_url} so GitHub can create the app."),
    );
    if let Err(err) = open_browser(&start_url) {
        emit_progress(
            &app,
            "opening",
            &format!("Open this URL in your browser: {start_url} ({err})"),
        );
    }
    emit_progress(
        &app,
        "waiting",
        "Waiting for GitHub to redirect back to this Mac.",
    );
    let (code, callback_state) = tokio::task::spawn_blocking(move || rx.recv())
        .await
        .map_err(|err| err.to_string())?
        .map_err(|_| "The GitHub callback server stopped.".to_string())?
        .map_err(|err| err)?;
    if !states_match(&state, &callback_state) {
        return Err("GitHub returned a state token that does not match this attempt.".into());
    }
    emit_progress(
        &app,
        "exchanging",
        "Exchanging the manifest code for the app id and private key.",
    );
    let created = exchange_manifest_code(&code)
        .await
        .map_err(|err| err.to_string())?;
    store_secret(&app, ACCOUNT_APP_KEY, &created.pem)?;
    let mut config = with_fleet(&app, |engine| engine.config().clone())?;
    apply_created_app(&mut config, scope, &target, &created.app_id);
    let snapshot = match persist_config(&app, config).await {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return Err(format!(
                "The private key is in the Keychain, but config.toml was not saved: {err}"
            ));
        }
    };
    let install = install_url(&created.slug);
    emit_progress(
        &app,
        "saved",
        &format!(
            "Saved app id {}. The private key is in the Keychain.",
            created.app_id
        ),
    );
    emit_progress(
        &app,
        "install",
        &format!("Install the app on the private target: {install}"),
    );
    Ok(manifest_result(created, install, snapshot))
}

fn manifest_result(created: CreatedApp, install: String, snapshot: Snapshot) -> ManifestFlowResult {
    ManifestFlowResult {
        app_id: created.app_id,
        slug: created.slug,
        html_url: created.html_url,
        install_url: install,
        pem_stored: true,
        snapshot,
    }
}

fn open_browser(url: &str) -> Result<(), String> {
    let result = if cfg!(target_os = "macos") {
        Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else {
        Command::new("xdg-open").arg(url).spawn()
    };
    result
        .map(|_| ())
        .map_err(|err| format!("open browser: {err}"))
}

fn serve_manifest(
    listener: TcpListener,
    start_html: String,
    expected_state: String,
    tx: mpsc::Sender<Result<(String, String), String>>,
) {
    let deadline = Instant::now() + Duration::from_secs(MANIFEST_TIMEOUT_SECS);
    let _ = listener.set_nonblocking(true);
    loop {
        if Instant::now() >= deadline {
            let _ = tx.send(Err("GitHub App creation timed out after 5 minutes.".into()));
            break;
        }
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(err) => {
                let _ = tx.send(Err(format!("local callback server: {err}")));
                break;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0u8; 8192];
        let mut read = 0usize;
        while read < buf.len() {
            match stream.read(&mut buf[read..]) {
                Ok(0) => break,
                Ok(count) => {
                    read += count;
                    if buf[..read].windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    break;
                }
                Err(_) => break,
            }
        }
        let text = String::from_utf8_lossy(&buf[..read]);
        match route_request(&text) {
            Ok(LocalRoute::Start) => {
                let _ = write_response(&mut stream, 200, "text/html", &start_html);
            }
            Ok(LocalRoute::Setup) => {
                let _ = write_response(&mut stream, 200, "text/html", setup_page_html());
            }
            Ok(LocalRoute::Callback { code, state }) => {
                if !states_match(&expected_state, &state) {
                    let page = callback_error_html(
                        "The GitHub state token did not match. Close this tab and start again from MiniRunner.",
                    );
                    let _ = write_response(&mut stream, 400, "text/html", &page);
                    continue;
                }
                let _ = write_response(&mut stream, 200, "text/html", callback_ok_html());
                let _ = tx.send(Ok((code, state)));
                break;
            }
            Ok(LocalRoute::NotFound) => {
                let _ = write_response(&mut stream, 404, "text/plain", "Not found");
            }
            Err(err) => {
                let page = callback_error_html(&err.to_string());
                let _ = write_response(&mut stream, 400, "text/html", &page);
            }
        }
    }
}

fn write_response(
    stream: &mut impl Write,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let response = http_response(status, content_type, body);
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

#[tauri::command]
pub async fn detect_github_installation(app: AppHandle) -> Result<InstallationDetection, String> {
    let config = with_fleet(&app, |engine| engine.config().clone())?;
    if config.github.app_id.trim().is_empty() {
        return Err("Create the GitHub App before detecting an installation.".into());
    }
    let pem = read_secret(&app, ACCOUNT_APP_KEY)?
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "GitHub App private key is not in the Keychain".to_string())?;
    let jwt =
        mint_app_jwt(&config.github.app_id, &pem, now_unix()).map_err(|err| err.to_string())?;
    let transport = ReqwestTransport::new("app-jwt").map_err(|err| err.to_string())?;
    let response = transport
        .send(HttpRequest {
            method: "GET".into(),
            url: "https://api.github.com/app/installations".into(),
            body: None,
            bearer_override: Some(jwt),
        })
        .await
        .map_err(|err| err.to_string())?;
    if response.status >= 300 {
        return Err(format!(
            "GitHub installations returned HTTP {}",
            response.status
        ));
    }
    let installations = parse_installations(&response.body).map_err(|err| err.to_string())?;
    let Some(found) =
        select_installation(&installations, config.github.scope, &config.github.target)
    else {
        let names = installations
            .iter()
            .map(|item| {
                if item.account_login.is_empty() {
                    item.id.clone()
                } else {
                    format!("{} ({})", item.account_login, item.id)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "No installation matches {}. GitHub returned: {}",
            config.github.target,
            if names.is_empty() {
                "none".into()
            } else {
                names
            }
        ));
    };
    let mut updated = config;
    apply_installation(&mut updated, &found.installation.id).map_err(|err| err.to_string())?;
    let snapshot = persist_config(&app, updated).await?;
    Ok(InstallationDetection {
        installation_id: found.installation.id,
        account_login: found.installation.account_login,
        target_type: found.installation.target_type,
        exact: found.exact,
        snapshot,
    })
}

#[tauri::command]
pub async fn test_github_connection(app: AppHandle) -> Result<ConnectionReport, String> {
    let config = with_fleet(&app, |engine| engine.config().clone())?;
    let evidence = gather_connection(&app, &config).await;
    Ok(assess_connection(&config.github, &evidence))
}

async fn gather_connection(app: &AppHandle, config: &Config) -> ConnectionEvidence {
    match config.github.auth_mode {
        AuthMode::Pat => {
            let pat = match read_secret(app, ACCOUNT_PAT) {
                Ok(Some(value)) if !value.trim().is_empty() => value,
                Ok(_) => {
                    return ConnectionEvidence::auth_failed("GitHub PAT is not in the Keychain")
                }
                Err(err) => return ConnectionEvidence::auth_failed(err),
            };
            let transport = match ReqwestTransport::new(pat) {
                Ok(transport) => transport,
                Err(err) => return ConnectionEvidence::auth_failed(err.to_string()),
            };
            let (auth_status, auth_detail) =
                fetch_status(&transport, "https://api.github.com/user", None).await;
            probe_permissions(config, &transport, auth_status, auth_detail, None).await
        }
        AuthMode::GithubApp => {
            if config.github.app_id.trim().is_empty() {
                return ConnectionEvidence::auth_failed(
                    "GitHub App id is missing. Create the app or enter the id.",
                );
            }
            let pem = match read_secret(app, ACCOUNT_APP_KEY) {
                Ok(Some(value)) if !value.trim().is_empty() => value,
                Ok(_) => {
                    return ConnectionEvidence::auth_failed(
                        "GitHub App private key is not in the Keychain",
                    )
                }
                Err(err) => return ConnectionEvidence::auth_failed(err),
            };
            let jwt = match mint_app_jwt(&config.github.app_id, &pem, now_unix()) {
                Ok(jwt) => jwt,
                Err(err) => return ConnectionEvidence::auth_failed(err.to_string()),
            };
            let transport = match ReqwestTransport::new("app-jwt") {
                Ok(transport) => transport,
                Err(err) => return ConnectionEvidence::auth_failed(err.to_string()),
            };
            let (auth_status, auth_detail) =
                fetch_status(&transport, "https://api.github.com/app", Some(jwt.clone())).await;
            if config.github.installation_id.trim().is_empty() {
                let mut evidence = ConnectionEvidence::auth_failed(
                    "Install the app and detect the installation id.",
                );
                evidence.auth_status = auth_status;
                evidence.auth_detail = auth_detail;
                evidence.target_detail = "Install the app and detect the installation id.".into();
                evidence.runners_detail = evidence.target_detail.clone();
                evidence.variables_detail = evidence.target_detail.clone();
                return evidence;
            }
            let (token, _) =
                match exchange_installation_token(&transport, &config.github.installation_id, &jwt)
                    .await
                {
                    Ok(token) => token,
                    Err(err) => {
                        let mut evidence = ConnectionEvidence::auth_failed(err.to_string());
                        evidence.auth_status = auth_status;
                        evidence.auth_detail = auth_detail;
                        evidence.target_detail = "Installation token was not issued.".into();
                        evidence.runners_detail = evidence.target_detail.clone();
                        evidence.variables_detail = evidence.target_detail.clone();
                        return evidence;
                    }
                };
            let authed = match ReqwestTransport::new(token) {
                Ok(transport) => transport,
                Err(err) => return ConnectionEvidence::auth_failed(err.to_string()),
            };
            probe_permissions(config, &authed, auth_status, auth_detail, None).await
        }
    }
}

async fn probe_permissions(
    config: &Config,
    transport: &ReqwestTransport,
    auth_status: u16,
    auth_detail: String,
    bearer: Option<String>,
) -> ConnectionEvidence {
    let scope = config.github.scope;
    let target = config.github.target.as_str();
    let (target_status, target_detail, target_private) =
        fetch_private(transport, &visibility_url(scope, target), bearer.clone()).await;
    let (runners_status, runners_detail) =
        fetch_status(transport, &runners_probe_url(scope, target), bearer.clone()).await;
    let (variables_status, variables_detail) =
        fetch_status(transport, &variables_collection_url(scope, target), bearer).await;
    ConnectionEvidence {
        auth_status,
        auth_detail,
        target_status,
        target_private,
        target_detail,
        runners_status,
        runners_detail,
        variables_status,
        variables_detail,
    }
}

async fn fetch_status(
    transport: &ReqwestTransport,
    url: &str,
    bearer: Option<String>,
) -> (u16, String) {
    match transport
        .send(HttpRequest {
            method: "GET".into(),
            url: url.into(),
            body: None,
            bearer_override: bearer,
        })
        .await
    {
        Ok(response) => (
            response.status,
            minirunner_core::connect::http_detail(response.status, &response.body),
        ),
        Err(err) => (0, err.to_string()),
    }
}

async fn fetch_private(
    transport: &ReqwestTransport,
    url: &str,
    bearer: Option<String>,
) -> (u16, String, Option<bool>) {
    match transport
        .send(HttpRequest {
            method: "GET".into(),
            url: url.into(),
            body: None,
            bearer_override: bearer,
        })
        .await
    {
        Ok(response) => (
            response.status,
            minirunner_core::connect::http_detail(response.status, &response.body),
            if (200..300).contains(&response.status) {
                minirunner_core::connect::private_flag(&response.body)
            } else {
                None
            },
        ),
        Err(err) => (0, err.to_string(), None),
    }
}
