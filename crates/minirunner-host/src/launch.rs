use std::process::Command;

use minirunner_core::launchd::LaunchAgentStatus;
#[cfg(target_os = "macos")]
use minirunner_core::launchd::{
    current_uid, current_user_plist_path, gui_domain, render_plist, resolve_program,
    service_target, LABEL,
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

// A native Actions listener can outlive the menu bar app. This optional
// login item only opens the local cleanup watcher, never the runner supervisor.
#[cfg(any(target_os = "macos", test))]
const CLEANUP_LABEL: &str = "com.minirunner.cleanup";

#[cfg(any(target_os = "macos", test))]
fn cleanup_plist(program: &std::path::Path) -> Result<String, String> {
    use minirunner_core::launchd::{validate_program_path, xml_escape};
    validate_program_path(program).map_err(|e| e.to_string())?;
    let program = xml_escape(program.to_str().unwrap_or_default());
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{CLEANUP_LABEL}</string>
<key>ProgramArguments</key>
<array><string>{program}</string><string>cleanup</string><string>--watch</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
<key>ThrottleInterval</key><integer>60</integer>
<key>ProcessType</key><string>Background</string>
</dict></plist>
"#
    ))
}

#[cfg(target_os = "macos")]
pub fn set_cleanup_login(enable: bool) -> Result<(), String> {
    use minirunner_core::launchd::DEFAULT_PROGRAM;
    use std::fs;
    let plist = current_user_plist_path()
        .map_err(|e| e.to_string())?
        .with_file_name(format!("{CLEANUP_LABEL}.plist"));
    let domain = gui_domain(current_uid());
    let service = format!("{domain}/{CLEANUP_LABEL}");
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    if enable && program != std::path::Path::new(DEFAULT_PROGRAM) {
        return Err(
            "Enable cleanup at login from the installed /Applications/MiniRunner.app.".into(),
        );
    }
    let xml = cleanup_plist(std::path::Path::new(DEFAULT_PROGRAM))?;
    if plist.is_symlink()
        || (plist.exists() && fs::read_to_string(&plist).as_deref().ok() != Some(&xml))
    {
        return Err("The cleanup login item has been modified. Check it before continuing.".into());
    }
    let loaded = launchctl(&["print", &service])?.status.success();
    if !enable {
        if loaded && !launchctl(&["bootout", &service])?.status.success() {
            return Err("Cannot stop the cleanup login item.".into());
        }
        if plist.exists() {
            fs::remove_file(plist).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let new = !plist.exists();
    if new {
        use std::io::Write;
        fs::create_dir_all(plist.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::File::create_new(&plist)
            .and_then(|mut f| f.write_all(xml.as_bytes()))
            .map_err(|e| e.to_string())?;
    }
    if !loaded {
        let output = launchctl(&["bootstrap", &domain, &plist.to_string_lossy()])?;
        if !output.status.success() {
            if new {
                let _ = fs::remove_file(&plist);
            }
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn set_cleanup_login(_: bool) -> Result<(), String> {
    Err("Cleanup at login requires macOS.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_is_independent_of_the_runner_login_item() {
        let xml =
            cleanup_plist(std::path::Path::new("/Applications/A & B.app/minirunner")).unwrap();
        assert!(xml.contains("A &amp; B.app"));
        assert!(xml.contains("<string>cleanup</string><string>--watch</string>"));
        assert!(!xml.contains("com.minirunner.app") && !xml.contains("<string>start</string>"));
        assert!(cleanup_plist(std::path::Path::new("minirunner")).is_err());
    }
}
