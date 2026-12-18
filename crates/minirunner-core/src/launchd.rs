//! macOS LaunchAgent plist generation. The Tauri shell writes the file and
//! calls `launchctl`. This module stays free of process execution so Linux CI
//! can test the XML, path checks, and service target.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const LABEL: &str = "com.minirunner.app";
pub const PLIST_FILE: &str = "com.minirunner.app.plist";
pub const DEFAULT_PROGRAM: &str = "/Applications/MiniRunner.app/Contents/MacOS/minirunner";
pub const STDOUT_LOG: &str = "/tmp/minirunner.out.log";
pub const STDERR_LOG: &str = "/tmp/minirunner.err.log";
pub const THROTTLE_INTERVAL: u32 = 5;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LaunchdError {
    #[error("launch agent path: {0}")]
    Path(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchAgentStatus {
    pub supported: bool,
    pub plist_present: bool,
    pub loaded: bool,
    pub label: String,
    pub plist_path: String,
    pub detail: String,
}

impl LaunchAgentStatus {
    pub fn unsupported() -> Self {
        Self {
            supported: false,
            plist_present: false,
            loaded: false,
            label: LABEL.into(),
            plist_path: String::new(),
            detail: "LaunchAgent KeepAlive is a macOS feature. This system can show the control, but it cannot register launchd.".into(),
        }
    }
}

pub fn launch_agents_dir(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents")
}

pub fn plist_path(home: &Path) -> PathBuf {
    launch_agents_dir(home).join(PLIST_FILE)
}

pub fn current_user_plist_path() -> Result<PathBuf, LaunchdError> {
    let home = dirs::home_dir()
        .ok_or_else(|| LaunchdError::Path("home directory was not found".into()))?;
    Ok(plist_path(&home))
}

pub fn gui_domain(uid: u32) -> String {
    format!("gui/{uid}")
}

pub fn service_target(uid: u32) -> String {
    format!("gui/{uid}/{LABEL}")
}

pub fn current_uid() -> u32 {
    #[cfg(unix)]
    {
        nix::unistd::Uid::current().as_raw()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn validate_program_path(path: &Path) -> Result<(), LaunchdError> {
    if path.as_os_str().is_empty() {
        return Err(LaunchdError::Path("program path is empty".into()));
    }
    if !path.is_absolute() {
        return Err(LaunchdError::Path("program path must be absolute".into()));
    }
    let text = path.to_str().ok_or_else(|| {
        LaunchdError::Path("program path must be valid Unicode so it can go in the plist".into())
    })?;
    if text.chars().any(|ch| ch.is_control()) {
        return Err(LaunchdError::Path(
            "program path contains a control character".into(),
        ));
    }
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(LaunchdError::Path(
            "program path must not contain ..".into(),
        ));
    }
    if text.len() > 1024 {
        return Err(LaunchdError::Path("program path is too long".into()));
    }
    Ok(())
}

pub fn resolve_program(current_exe: Option<&Path>) -> PathBuf {
    if let Some(path) = current_exe {
        if validate_program_path(path).is_ok() {
            return path.to_path_buf();
        }
    }
    PathBuf::from(DEFAULT_PROGRAM)
}

pub fn render_plist(program: &Path) -> Result<String, LaunchdError> {
    validate_program_path(program)?;
    let program = xml_escape(program.to_str().unwrap_or_default());
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
	<key>ThrottleInterval</key>
	<integer>{THROTTLE_INTERVAL}</integer>
	<key>StandardOutPath</key>
	<string>{STDOUT_LOG}</string>
	<key>StandardErrorPath</key>
	<string>{STDERR_LOG}</string>
</dict>
</plist>
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_enables_keepalive_and_escapes_the_program_path() {
        let program = PathBuf::from("/Applications/Mini & Runner.app/Contents/MacOS/mini<runner>");
        let xml = render_plist(&program).unwrap();
        assert!(xml.contains("<key>KeepAlive</key>"));
        assert!(xml.contains("<key>RunAtLoad</key>"));
        assert!(xml.contains("<true/>"));
        assert!(xml.contains("<key>ThrottleInterval</key>"));
        assert!(xml.contains("<integer>5</integer>"));
        assert!(xml.contains("<string>com.minirunner.app</string>"));
        assert!(xml.contains("Mini &amp; Runner.app"));
        assert!(xml.contains("mini&lt;runner&gt;"));
        assert!(!xml.contains("mini<runner>"));
        assert!(xml.contains(STDOUT_LOG));
        assert!(xml.contains(STDERR_LOG));
    }

    #[test]
    fn path_validation_rejects_relative_parent_and_control_characters() {
        assert!(validate_program_path(Path::new("minirunner")).is_err());
        assert!(validate_program_path(Path::new("/tmp/../Applications/minirunner")).is_err());
        assert!(validate_program_path(Path::new("/tmp/mini\nrunner")).is_err());
        assert!(validate_program_path(Path::new("")).is_err());
        validate_program_path(Path::new(DEFAULT_PROGRAM)).unwrap();
    }

    #[test]
    fn resolve_program_prefers_a_valid_current_executable() {
        let current = Path::new("/usr/local/bin/minirunner");
        assert_eq!(resolve_program(Some(current)), current);
        assert_eq!(
            resolve_program(Some(Path::new("relative"))),
            PathBuf::from(DEFAULT_PROGRAM)
        );
        assert_eq!(resolve_program(None), PathBuf::from(DEFAULT_PROGRAM));
    }

    #[test]
    fn service_target_uses_the_gui_domain() {
        assert_eq!(gui_domain(501), "gui/501");
        assert_eq!(service_target(501), "gui/501/com.minirunner.app");
        let home = Path::new("/Users/mini");
        assert_eq!(
            plist_path(home),
            PathBuf::from("/Users/mini/Library/LaunchAgents/com.minirunner.app.plist")
        );
    }

    #[test]
    fn unsupported_status_is_explicit() {
        let status = LaunchAgentStatus::unsupported();
        assert!(!status.supported);
        assert!(!status.loaded);
        assert!(status.detail.contains("macOS"));
    }
}
