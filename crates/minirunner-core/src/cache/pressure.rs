//! Secondary cleanup for *explicitly enrolled* build trees. Never scan the
//! whole home directory, and never accept an arbitrary path to remove.
use super::gb_to_bytes;
use crate::config::CacheConfig;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

mod sources;
pub use sources::{is_native_runner, is_next_project};

#[cfg(test)]
mod tests;

pub const MIN_AGE: u64 = 86_400;
const WORKSPACE_MIN_AGE: u64 = 7 * MIN_AGE;
const CARGO_TAG: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

pub fn validate_sources(cache: &CacheConfig) -> Result<(), &'static str> {
    for path in cache.cleanup_projects.iter().chain(&cache.cleanup_runners) {
        let relative = path.strip_prefix("~/").unwrap_or_default();
        if relative.split('/').any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || s == "_work"
                || s.contains(['*', '?', '\\'])
                || s.chars().any(char::is_control)
        }) || matches!(
            relative.split('/').next(),
            Some("Library" | "Downloads" | "Applications")
        ) {
            return Err(
                "Use a project or runner root under your home folder, such as ~/dev/example",
            );
        }
    }
    for name in &cache.cleanup_ci {
        if !name.ends_with("-ci")
            || name.len() <= 3
            || name.starts_with('.')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err("Use cache folder names such as example-ci in cache.cleanup_ci");
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct Report {
    /// Planned paths for preview, or successful removals for an actual pass.
    pub paths: Vec<PathBuf>,
    pub estimated_bytes: u64,
    pub deferred: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Candidate {
    path: PathBuf,
    inode: u64,
    modified: u64,
    bytes: u64,
}

fn real_dir(path: &Path, dev: u64) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.dev() == dev)
        && path.canonicalize().is_ok_and(|p| p == path)
        && path
            .join(".minirunner-active")
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

fn plain_file(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}

fn cargo_target(root: &Path, dev: u64) -> bool {
    let tag = root.join("target/CACHEDIR.TAG");
    let mut signature = [0; CARGO_TAG.len()];
    plain_file(&root.join("Cargo.toml"))
        && real_dir(&root.join("target"), dev)
        && plain_file(&tag)
        && File::open(tag)
            .and_then(|mut f| f.read_exact(&mut signature))
            .is_ok()
        && signature == CARGO_TAG
        && real_dir(&root.join("target/debug"), dev)
        && plain_file(&root.join("target/debug/.cargo-lock"))
}

fn folders(cache: &CacheConfig, home: &Path, dev: u64, now: u64) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for project in &cache.cleanup_projects {
        let root = home.join(&project[2..]);
        if !real_dir(&root, dev) {
            continue;
        }
        if cargo_target(&root, dev) {
            for name in ["build", "incremental"] {
                paths.push(root.join("target/debug").join(name));
            }
        }
        sources::next_build(&root, dev, &mut paths);
        if plain_file(&root.join("pubspec.yaml")) && plain_file(&root.join(".metadata")) {
            if real_dir(&root.join(".dart_tool"), dev) {
                paths.push(root.join(".dart_tool/flutter_build"));
            }
            if real_dir(&root.join("build"), dev) {
                paths.push(root.join("build/test_cache"));
                if real_dir(&root.join("build/app"), dev) {
                    paths.push(root.join("build/app/intermediates"));
                }
            }
        }
    }
    for runner in &cache.cleanup_runners {
        sources::runner_workspaces(&home.join(&runner[2..]), dev, now, &mut paths)?;
    }
    if cache.cleanup_xcode {
        sources::xcode(home, dev, &mut paths)?;
    }
    for name in &cache.cleanup_ci {
        let root = home.join("Library/Caches").join(name);
        if !real_dir(&root, dev) {
            continue;
        }
        let next = root.join("next");
        if real_dir(&next, dev) {
            for entry in fs::read_dir(next)? {
                let entry = entry?;
                if !entry
                    .file_name()
                    .to_string_lossy()
                    .strip_prefix("pr-")
                    .is_some_and(digits)
                    || !real_dir(&entry.path(), dev)
                {
                    continue;
                }
                for key in fs::read_dir(entry.path())? {
                    let key = key?;
                    let name = key.file_name();
                    let name = name.to_string_lossy();
                    if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
                        paths.push(key.path());
                    }
                }
            }
        }
        let store = root.join("pnpm-store");
        if real_dir(&store, dev) {
            for entry in fs::read_dir(store)? {
                let entry = entry?;
                if entry
                    .file_name()
                    .to_string_lossy()
                    .strip_prefix('v')
                    .is_some_and(digits)
                    && real_dir(&entry.path().join("index"), dev)
                    && real_dir(&entry.path().join("files"), dev)
                {
                    paths.push(entry.path());
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn digits(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

// A new nested build artifact is activity, even when the top-level mtime
// hasn't changed. Unknown objects, mount points and active markers veto the
// entire unit. Do not follow a symlink, including the root of a candidate.
fn inspect(path: &Path, dev: u64, now: u64) -> io::Result<Option<Candidate>> {
    if !real_dir(path, dev) {
        return Ok(None);
    }
    let workspace = path.ancestors().any(|p| p.ends_with("_work"));
    let min_age = if workspace {
        WORKSPACE_MIN_AGE
    } else {
        MIN_AGE
    };
    // Next.js and pnpm create dependency links. Walk only real directories.
    // remove_dir_all unlinks nested links without traversing their targets.
    let allow_links = path.ends_with(".next") || path.ends_with("node_modules");
    let mut candidate = Candidate {
        path: path.to_owned(),
        inode: path.symlink_metadata()?.ino(),
        modified: 0,
        bytes: 0,
    };
    let mut stack = vec![path.to_owned()];
    while let Some(current) = stack.pop() {
        let meta = current.symlink_metadata()?;
        if meta.dev() != dev
            || !(meta.is_file() || meta.is_dir() || (allow_links && meta.is_symlink()))
            || current.file_name().is_some_and(|n| {
                matches!(
                    n.to_str(),
                    Some(".git" | "_work" | ".minirunner-active" | ".env")
                ) || n.as_encoded_bytes().starts_with(b".env.")
            })
            || current.extension().is_some_and(|n| {
                matches!(
                    n.to_str(),
                    Some("dmg" | "ipa" | "xcarchive" | "apk" | "aab" | "pkg")
                )
            })
        {
            return Ok(None);
        }
        let modified = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if now.saturating_sub(modified) < min_age {
            return Ok(None);
        }
        candidate.modified = candidate.modified.max(modified);
        if meta.is_dir() {
            for child in fs::read_dir(&current)? {
                stack.push(child?.path());
            }
        } else if meta.is_file() {
            candidate.bytes = candidate
                .bytes
                .saturating_add(meta.blocks().saturating_mul(512));
        }
    }
    Ok((candidate.bytes > 0 && sources::git_allows(path)).then_some(candidate))
}

fn cargo_locks(path: &Path) -> Option<Vec<File>> {
    let debug = path.parent()?;
    let mut locks = Vec::new();
    if debug.ends_with("target/debug") {
        for name in [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"] {
            let lock = debug.join(name);
            if name != ".cargo-lock" && !lock.try_exists().ok()? {
                continue;
            }
            if !plain_file(&lock) {
                return None;
            }
            let file = File::open(lock).ok()?;
            file.try_lock().ok()?;
            locks.push(file);
        }
    }
    Some(locks)
}

/// Only called after the managed cache has had a chance to recover space.
/// Free space is re-read after each deletion: APFS clones and pnpm hard links
/// are not independent copies. The guard is re-checked immediately before use.
pub fn sweep(
    cache: &CacheConfig,
    home: &Path,
    now: u64,
    apply: bool,
    mut free: impl FnMut() -> io::Result<u64>,
    mut idle: impl FnMut(&Path) -> io::Result<bool>,
) -> io::Result<Report> {
    validate_sources(cache).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let mut report = Report::default();
    let threshold = gb_to_bytes(cache.disk_free_watermark_gb as f64);
    if !cache.auto_cleanup || !cache.has_local_sources() || free()? >= threshold {
        return Ok(report);
    }
    let home = home.canonicalize()?;
    let dev = home.metadata()?.dev();
    let mut units = Vec::new();
    for path in folders(cache, &home, dev, now)? {
        if let Some(candidate) = inspect(&path, dev, now)? {
            units.push(candidate);
        }
    }
    units.sort_by_key(|c| c.modified);
    for candidate in units {
        let path = &candidate.path;
        let available = free()?;
        if available.saturating_add(if apply { 0 } else { report.estimated_bytes }) >= threshold {
            break;
        }
        let Some(_locks) = cargo_locks(path) else {
            report.deferred = true;
            continue;
        };
        if !idle(path)? {
            report.deferred = true;
            continue;
        }
        if apply {
            if !folders(cache, &home, dev, now)?.contains(path)
                || inspect(path, dev, now)?.as_ref() != Some(&candidate)
                || !idle(path)?
            {
                report.deferred = true;
                continue;
            }
            if free()? >= threshold {
                break;
            }
            fs::remove_dir_all(path)?;
        }
        report.estimated_bytes = report.estimated_bytes.saturating_add(candidate.bytes);
        report.paths.push(candidate.path);
    }
    Ok(report)
}
