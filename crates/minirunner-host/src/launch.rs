use std::process::Command;

use minirunner_core::launchd::LaunchAgentStatus;
#[cfg(target_os = "macos")]
use minirunner_core::launchd::{
    current_uid, current_user_plist_path, gui_domain, render_plist, resolve_program, service_target,
    LABEL,
};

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
    let _ = launchctl(&["bootout", &service_target(uid)]);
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
fn launchctl(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("launchctl")
        .args(args)
        .output()
        .map_err(|err| format!("launchctl: {err}"))
}
