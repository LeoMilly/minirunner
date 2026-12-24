//! Disk-pressure cleanup also works on Macs using a native Actions listener.
//! This path never initializes a GitHub client, Keychain or a Docker engine.
use minirunner_core::cache::{gb_to_bytes, pressure};
use minirunner_core::config::{
    default_config_path, default_work_root, expand_tilde, CacheConfig, Config,
};
use minirunner_core::monitor::disk_usage_gb;
use minirunner_core::timeutil::now_unix;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::Path;

pub fn project_name(value: &str, adding: bool) -> Result<String, String> {
    enrolled_path(value, adding, false)
}

pub fn runner_name(value: &str, adding: bool) -> Result<String, String> {
    enrolled_path(value, adding, true)
}

fn enrolled_path(value: &str, adding: bool, runner: bool) -> Result<String, String> {
    let home = expand_tilde("~");
    let path = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(expand_tilde(value));
    let relative = path
        .strip_prefix(&home)
        .map_err(|_| "Choose a project inside your home directory.")?;
    let name = format!("~/{}", relative.display());
    if adding {
        if path.canonicalize().ok() != home.canonicalize().ok().map(|p| p.join(relative)) {
            return Err("Choose a real directory under your home folder.".into());
        }
        if runner {
            if !pressure::is_native_runner(&path) {
                return Err("Choose a registered runner directory with .runner and _work.".into());
            }
        } else if !(path.join("Cargo.toml").is_file()
            || (path.join("pubspec.yaml").is_file() && path.join(".metadata").is_file())
            || pressure::is_next_project(&path))
        {
            return Err(
                "Select a Rust, Flutter or Next.js project root inside your home directory.".into(),
            );
        }
    }
    Ok(name)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LastCleanup {
    pub at_unix: u64,
    pub count: usize,
    pub recovered_bytes: u64,
}

pub fn last_cleanup() -> Option<LastCleanup> {
    serde_json::from_slice(&fs::read(default_config_path().with_file_name("cleanup.json")).ok()?)
        .ok()
}

pub(crate) fn record(count: usize, before: u64, after: u64) -> io::Result<()> {
    if count > 0 {
        let result = LastCleanup {
            at_unix: now_unix(),
            count,
            recovered_bytes: after.saturating_sub(before),
        };
        let path = default_config_path().with_file_name("cleanup.json");
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        let mut file = File::create_new(&temp)?;
        if let Err(err) = serde_json::to_writer(&mut file, &result)
            .map_err(io::Error::from)
            .and_then(|_| fs::rename(&temp, &path))
        {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
    }
    Ok(())
}

#[cfg(any(test, target_os = "macos"))]
fn build_processes(commands: &str) -> bool {
    commands.lines().any(|line| {
        matches!(
            line.trim().rsplit('/').next(),
            Some(
                "Runner.Worker"
                    | "cargo"
                    | "rustc"
                    | "rustdoc"
                    | "xcodebuild"
                    | "Xcode"
                    | "swift-frontend"
                    | "pnpm"
                    | "pnpm.cjs"
                    | "gradlew"
                    | "gradle"
                    | "flutter"
                    | "dart"
                    | "dartvm"
                    | "swift-build"
            )
        )
    })
}

#[cfg(target_os = "macos")]
fn native_idle(path: &Path) -> io::Result<bool> {
    use minirunner_core::launchd::current_uid;
    use std::process::Command;
    let uid = current_uid().to_string();
    let ps = Command::new("/bin/ps")
        .args(["-U", &uid, "-o", "comm="])
        .output()?;
    if !ps.status.success() || ps.stdout.is_empty() {
        return Err(io::Error::other("Cannot check active builds"));
    }
    if build_processes(&String::from_utf8_lossy(&ps.stdout)) {
        return Ok(false);
    }
    // Query open file names only, never process arguments or environment variables.
    let files = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-F0n", "-u", &uid])
        .output()?;
    if !files.status.success() || files.stdout.is_empty() {
        return Err(io::Error::other("Cannot check open files"));
    }
    Ok(!has_open_file(&files.stdout, activity_scope(path)))
}

// An idle Next.js server may only have its project open as cwd, with no open
// descriptor under .next. Scope this check to its own project, not all Node jobs.
#[cfg(any(test, target_os = "macos"))]
fn activity_scope(path: &Path) -> &Path {
    if path.ends_with(".next") || path.ends_with("node_modules") {
        path.parent().unwrap_or(path)
    } else {
        path
    }
}

#[cfg(not(target_os = "macos"))]
fn native_idle(_: &Path) -> io::Result<bool> {
    Ok(false)
}

#[cfg(any(test, target_os = "macos"))]
fn has_open_file(data: &[u8], path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    data.split(|b| *b == 0)
        .filter_map(|field| {
            field
                .strip_prefix(b"\n")
                .unwrap_or(field)
                .strip_prefix(b"n")
        })
        .any(|name| Path::new(std::ffi::OsStr::from_bytes(name)).starts_with(path))
}

fn standalone_idle() -> io::Result<bool> {
    let root = default_work_root();
    // A separate listener may survive a supervisor crash. Never trust a
    // stale dashboard's idle count, or interfere with a live supervisor.
    let lock_path = root.join(".supervisor.lock");
    if lock_path.try_exists()? && File::open(lock_path)?.try_lock().is_err() {
        return Ok(false);
    }
    match fs::read(root.join("fleet.json")) {
        Ok(data) => Ok(serde_json::from_slice::<Vec<serde_json::Value>>(&data)?.is_empty()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(err),
    }
}

pub fn local_pass(cache: &CacheConfig, apply: bool) -> io::Result<pressure::Report> {
    run(cache, apply, standalone_idle)
}

pub(crate) fn run(
    cache: &CacheConfig,
    apply: bool,
    idle: impl Fn() -> io::Result<bool>,
) -> io::Result<pressure::Report> {
    let home = expand_tilde("~");
    let free = || {
        disk_usage_gb(&home)
            .filter(|(available, total)| *total > 0. && *available >= 0.)
            .map(|(available, _)| gb_to_bytes(available))
            .ok_or_else(|| io::Error::other("Cannot measure home volume"))
    };
    if !cache.auto_cleanup
        || !cache.has_local_sources()
        || free()? >= gb_to_bytes(cache.disk_free_watermark_gb as f64)
    {
        return Ok(pressure::Report::default());
    }
    let config = default_config_path();
    let lock = apply
        .then(|| {
            File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(config.with_file_name("cleanup.lock"))
        })
        .transpose()?;
    if lock.as_ref().is_some_and(|file| file.try_lock().is_err()) || !idle()? {
        return Ok(pressure::Report {
            deferred: true,
            ..Default::default()
        });
    }
    let before = free()?;
    let report = pressure::sweep(cache, &home, now_unix(), apply, free, |path| {
        if !native_idle(path)? || !idle()? {
            return Ok(false);
        }
        Ok(Config::load_path(&config).is_ok_and(|cfg| cfg.cache == *cache))
    })?;
    if apply {
        record(report.paths.len(), before, free()?)?;
    }
    Ok(report)
}

pub fn watch() -> ! {
    loop {
        if let Ok(config) = Config::load_path(&default_config_path()) {
            if let Err(err) = local_pass(&config.cache, true) {
                eprintln!("MiniRunner cleanup: {err}");
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_busy_workers_and_builds_but_allow_an_idle_listener() {
        assert!(!build_processes("/opt/Runner.Listener\n/usr/bin/ps\n"));
        for tool in [
            "Runner.Worker",
            "rustc",
            "cargo",
            "flutter",
            "xcodebuild",
            "pnpm",
        ] {
            assert!(build_processes(&format!("/opt/{tool}\n")));
        }
    }

    #[test]
    fn open_files_match_components_including_spaces() {
        let files = b"p100\0\nn/Users/me/my cache/index\0n/Users/me/other\0";
        assert!(has_open_file(files, Path::new("/Users/me/my cache")));
        assert!(has_open_file(files, Path::new("/Users/me/other")));
        assert!(!has_open_file(files, Path::new("/Users/me/my")));
    }

    #[test]
    fn server_cwd_protects_only_its_own_project() {
        let files = b"p9\0\nfcwd\0n/Users/me/web\0";
        for leaf in [".next", "node_modules"] {
            assert!(has_open_file(
                files,
                activity_scope(&Path::new("/Users/me/web").join(leaf))
            ));
            assert!(!has_open_file(
                files,
                activity_scope(&Path::new("/Users/me/web2").join(leaf))
            ));
        }
    }
}
