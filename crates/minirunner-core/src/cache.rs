//! Shared LRU cache. Ephemeral `_work` directories are not cache and are wiped
//! when a job exits. Locked entries used by an active job are never evicted.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use thiserror::Error;

pub mod pressure;

pub const LOG_MAX_AGE_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("refusing to delete path outside the cache root: {0}")]
    UnsafePath(String),
    #[error("cache io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheKind {
    Pnpm,
    Npm,
    Yarn,
    Next,
    Cargo,
    Go,
    Pip,
    DerivedData,
    Homebrew,
    CocoaPods,
    Spm,
    Logs,
    Other,
}

impl CacheKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Npm => "npm",
            Self::Yarn => "yarn",
            Self::Next => "next",
            Self::Cargo => "cargo",
            Self::Go => "go",
            Self::Pip => "pip",
            Self::DerivedData => "derived_data",
            Self::Homebrew => "homebrew",
            Self::CocoaPods => "cocoapods",
            Self::Spm => "spm",
            Self::Logs => "logs",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheRecord {
    pub path: PathBuf,
    pub kind: CacheKind,
    pub size_bytes: u64,
    pub last_access_unix: u64,
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvictReason {
    Expired,
    OverBudget,
    DiskWatermark,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictDecision {
    pub path: PathBuf,
    pub reason: EvictReason,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictConfig {
    pub max_total_bytes: u64,
    pub max_age_secs: u64,
    pub disk_free_bytes: u64,
    pub disk_watermark_bytes: u64,
    pub now_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictPlan {
    pub delete: Vec<EvictDecision>,
    pub kept_locked: Vec<PathBuf>,
    pub bytes_freed: u64,
    pub bytes_after: u64,
}

pub fn gb_to_bytes(gb: f64) -> u64 {
    if gb <= 0.0 {
        return 0;
    }
    (gb * 1_073_741_824.0).round() as u64
}

pub fn is_ephemeral_work_path(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "_work")
}

pub fn classify_path(path: &Path) -> CacheKind {
    let text = path
        .to_string_lossy()
        .to_ascii_lowercase()
        .replace('\\', "/");
    if text.contains("/logs/") || text.ends_with("/logs") || text.contains(".log") {
        return CacheKind::Logs;
    }
    if text.contains(".next/cache") || text.contains("/next/") {
        return CacheKind::Next;
    }
    if text.contains("pnpm") {
        return CacheKind::Pnpm;
    }
    if text.contains("/.npm") || text.contains("/npm/") || text.ends_with("/npm") {
        return CacheKind::Npm;
    }
    if text.contains("yarn") {
        return CacheKind::Yarn;
    }
    if text.contains("deriveddata")
        || text.contains("derived-data")
        || text.contains("derived_data")
    {
        return CacheKind::DerivedData;
    }
    if text.contains("cocoapods") || text.contains("/pods/") {
        return CacheKind::CocoaPods;
    }
    if text.contains("sourcepackages") || text.contains("/spm/") || text.ends_with("/spm") {
        return CacheKind::Spm;
    }
    if text.contains("homebrew") || text.contains("/cellar/") {
        return CacheKind::Homebrew;
    }
    if text.contains("/cargo/") || text.contains(".cargo") {
        return CacheKind::Cargo;
    }
    if text.contains("/go/") || text.contains("pkg/mod") {
        return CacheKind::Go;
    }
    if text.contains("pip") {
        return CacheKind::Pip;
    }
    CacheKind::Other
}

/// Oldest-accessed unlocked entries go first. Age, total size, and free-disk watermark
/// can all force eviction. Locked paths stay even when they are the oldest or the largest.
pub fn plan_eviction(entries: &[CacheRecord], config: &EvictConfig) -> EvictPlan {
    let mut delete = Vec::new();
    let mut pool: Vec<&CacheRecord> = Vec::new();

    for entry in entries {
        if is_ephemeral_work_path(&entry.path) {
            if !entry.locked {
                delete.push(EvictDecision {
                    path: entry.path.clone(),
                    reason: EvictReason::Expired,
                    bytes: entry.size_bytes,
                });
            }
            continue;
        }
        if entry.locked {
            pool.push(entry);
            continue;
        }
        let age = config.now_unix.saturating_sub(entry.last_access_unix);
        let log_expired = entry.kind == CacheKind::Logs && age > LOG_MAX_AGE_SECS;
        let age_expired = config.max_age_secs > 0 && age > config.max_age_secs;
        if log_expired || age_expired {
            delete.push(EvictDecision {
                path: entry.path.clone(),
                reason: EvictReason::Expired,
                bytes: entry.size_bytes,
            });
        } else {
            pool.push(entry);
        }
    }

    let expired_bytes: u64 = delete.iter().map(|decision| decision.bytes).sum();
    let mut total: u64 = pool.iter().map(|entry| entry.size_bytes).sum();
    let mut disk_free = config.disk_free_bytes.saturating_add(expired_bytes);

    let mut unlocked: Vec<&CacheRecord> =
        pool.iter().copied().filter(|entry| !entry.locked).collect();
    unlocked.sort_by(|left, right| {
        left.last_access_unix
            .cmp(&right.last_access_unix)
            .then_with(|| left.path.cmp(&right.path))
    });

    for entry in unlocked {
        let needs_budget = total > config.max_total_bytes;
        let needs_disk = disk_free < config.disk_watermark_bytes;
        if !needs_budget && !needs_disk {
            break;
        }
        let reason = if needs_budget {
            EvictReason::OverBudget
        } else {
            EvictReason::DiskWatermark
        };
        delete.push(EvictDecision {
            path: entry.path.clone(),
            reason,
            bytes: entry.size_bytes,
        });
        total = total.saturating_sub(entry.size_bytes);
        disk_free = disk_free.saturating_add(entry.size_bytes);
    }

    EvictPlan {
        bytes_freed: delete.iter().map(|decision| decision.bytes).sum(),
        bytes_after: total,
        kept_locked: entries
            .iter()
            .filter(|entry| entry.locked)
            .map(|entry| entry.path.clone())
            .collect(),
        delete,
    }
}

pub fn plan_log_rotation(entries: &[CacheRecord], now_unix: u64) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|entry| entry.kind == CacheKind::Logs && !entry.locked)
        .filter(|entry| now_unix.saturating_sub(entry.last_access_unix) > LOG_MAX_AGE_SECS)
        .map(|entry| entry.path.clone())
        .collect()
}

pub fn path_within_root(root: &Path, candidate: &Path) -> bool {
    let root = normalize_path(root);
    let candidate = normalize_path(candidate);
    candidate.starts_with(&root) && candidate != root
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn apply_deletions(root: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, CacheError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    if root.is_symlink() {
        return Err(CacheError::UnsafePath(root.display().to_string()));
    }
    fs::create_dir_all(root)?;
    let root_canon = root.canonicalize()?;
    let mut deleted = Vec::new();
    for path in paths {
        let relative = path
            .strip_prefix(root)
            .or_else(|_| path.strip_prefix(&root_canon))
            .map_err(|_| CacheError::UnsafePath(path.display().to_string()))?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(CacheError::UnsafePath(path.display().to_string()));
        }
        if path.try_exists()? {
            let canon = path.canonicalize()?;
            if canon != root_canon.join(relative)
                || path.is_symlink()
                || is_ephemeral_work_path(relative)
                || path
                    .ancestors()
                    .take_while(|p| p.starts_with(root))
                    .any(locked_marker)
            {
                return Err(CacheError::UnsafePath(path.display().to_string()));
            }
            if canon.is_dir() {
                fs::remove_dir_all(&canon)?;
            } else {
                fs::remove_file(&canon)?;
            }
        }
        deleted.push(path.clone());
    }
    Ok(deleted)
}

pub fn scan_cache_dir(
    root: &Path,
    locked_prefixes: &[PathBuf],
) -> Result<Vec<CacheRecord>, CacheError> {
    if root.is_symlink() {
        return Err(CacheError::UnsafePath(root.display().to_string()));
    }
    if !root.try_exists()? || locked_marker(root) {
        return Ok(Vec::new());
    }
    let mut records = Vec::new();
    let categories = fs::read_dir(root)?;
    for category in categories {
        let category = category?;
        let category_path = category.path();
        if category_path.is_symlink() || !category_path.is_dir() || locked_marker(&category_path) {
            continue;
        }
        if category_path
            .file_name()
            .is_some_and(|name| name == "work" || name == "_work")
        {
            continue;
        }
        let children = fs::read_dir(&category_path)?;
        let mut saw_child = false;
        for child in children {
            let child = child?;
            saw_child = true;
            if child.file_type()?.is_symlink()
                || child.file_name() == "_work"
                || child.file_name() == "work"
            {
                continue;
            }
            records.push(record_for(&child.path(), locked_prefixes)?);
        }
        if !saw_child {
            records.push(record_for(&category_path, locked_prefixes)?);
        }
    }
    Ok(records)
}

fn locked_marker(path: &Path) -> bool {
    path.is_dir()
        && !path
            .join(".minirunner-active")
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

// Collect size, age and locks in a single walk. A lock or workspace at any
// depth protects the entire unit. Directory symlinks never extend the scan.
fn record_for(path: &Path, locked_prefixes: &[PathBuf]) -> Result<CacheRecord, CacheError> {
    use std::os::unix::fs::MetadataExt;
    let dev = path.symlink_metadata()?.dev();
    let mut record = CacheRecord {
        kind: classify_path(path),
        size_bytes: 0,
        last_access_unix: 0,
        locked: locked_prefixes
            .iter()
            .any(|prefix| path.starts_with(prefix) || prefix.starts_with(path)),
        path: path.to_owned(),
    };
    let mut stack = vec![path.to_owned()];
    while let Some(current) = stack.pop() {
        if current
            .file_name()
            .is_some_and(|name| name == ".minirunner-active" || name == "_work")
        {
            record.locked = true;
            continue;
        }
        let meta = current.symlink_metadata()?;
        if meta.dev() != dev {
            record.locked = true;
            continue;
        }
        if meta.is_symlink() {
            continue;
        }
        record.last_access_unix = record.last_access_unix.max(
            meta.modified()?
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        );
        if meta.is_file() {
            record.size_bytes = record.size_bytes.saturating_add(meta.len());
        } else if meta.is_dir() {
            for entry in fs::read_dir(current)? {
                stack.push(entry?.path());
            }
        } else {
            record.locked = true;
        }
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(path: &str, kind: CacheKind, size: u64, access: u64, locked: bool) -> CacheRecord {
        CacheRecord {
            path: PathBuf::from(path),
            kind,
            size_bytes: size,
            last_access_unix: access,
            locked,
        }
    }

    fn loose_budget(now: u64) -> EvictConfig {
        EvictConfig {
            max_total_bytes: 10_000,
            max_age_secs: 14 * 86_400,
            disk_free_bytes: gb_to_bytes(100.0),
            disk_watermark_bytes: gb_to_bytes(25.0),
            now_unix: now,
        }
    }

    #[test]
    fn evicts_oldest_first_and_keeps_active_job_locks() {
        let now = 10_000;
        let entries = vec![
            record("/cache/pnpm/old", CacheKind::Pnpm, 100, 10, false),
            record("/cache/pnpm/newer", CacheKind::Pnpm, 100, 50, false),
            record("/cache/cargo/locked", CacheKind::Cargo, 100, 1, true),
        ];
        let mut config = loose_budget(now);
        config.max_total_bytes = 150;
        let plan = plan_eviction(&entries, &config);
        let deleted: Vec<_> = plan.delete.iter().map(|item| item.path.clone()).collect();
        assert_eq!(
            deleted,
            vec![
                PathBuf::from("/cache/pnpm/old"),
                PathBuf::from("/cache/pnpm/newer")
            ]
        );
        assert_eq!(plan.kept_locked, vec![PathBuf::from("/cache/cargo/locked")]);
        assert_eq!(plan.bytes_after, 100);
        assert!(plan
            .delete
            .iter()
            .all(|item| item.reason == EvictReason::OverBudget));
    }

    #[test]
    fn expired_and_log_rotation_skip_locked_entries() {
        let now = 50 * 86_400;
        let entries = vec![
            record(
                "/cache/pip/stale",
                CacheKind::Pip,
                10,
                now - 15 * 86_400,
                false,
            ),
            record("/cache/pip/fresh", CacheKind::Pip, 10, now - 86_400, false),
            record(
                "/cache/logs/app.log",
                CacheKind::Logs,
                10,
                now - 8 * 86_400,
                false,
            ),
            record(
                "/cache/logs/active.log",
                CacheKind::Logs,
                10,
                now - 8 * 86_400,
                true,
            ),
            record(
                "/cache/npm/busy",
                CacheKind::Npm,
                10,
                now - 40 * 86_400,
                true,
            ),
        ];
        let plan = plan_eviction(&entries, &loose_budget(now));
        let deleted: Vec<_> = plan
            .delete
            .iter()
            .map(|item| item.path.display().to_string())
            .collect();
        assert!(deleted.iter().any(|path| path.ends_with("stale")));
        assert!(deleted.iter().any(|path| path.ends_with("app.log")));
        assert!(!deleted.iter().any(|path| path.contains("fresh")));
        assert!(!deleted.iter().any(|path| path.contains("active.log")));
        assert!(!deleted.iter().any(|path| path.contains("busy")));
        assert_eq!(plan_log_rotation(&entries, now).len(), 1);
    }

    #[test]
    fn disk_watermark_evicts_until_free_space_recovers() {
        let entries = vec![
            record("/cache/go/a", CacheKind::Go, 6, 1, false),
            record("/cache/go/b", CacheKind::Go, 6, 2, false),
            record("/cache/go/c", CacheKind::Go, 6, 3, false),
            record("/cache/go/locked", CacheKind::Go, 6, 0, true),
        ];
        let config = EvictConfig {
            max_total_bytes: 10_000,
            max_age_secs: 100_000,
            disk_free_bytes: 20,
            disk_watermark_bytes: 30,
            now_unix: 100,
        };
        let plan = plan_eviction(&entries, &config);
        assert_eq!(plan.delete.len(), 2);
        assert_eq!(plan.delete[0].reason, EvictReason::DiskWatermark);
        assert_eq!(plan.delete[0].path, PathBuf::from("/cache/go/a"));
        assert_eq!(plan.delete[1].path, PathBuf::from("/cache/go/b"));
        assert!(plan.kept_locked.iter().any(|path| path.ends_with("locked")));
    }

    #[test]
    fn apply_deletions_refuses_paths_outside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        fs::create_dir_all(root.join("pnpm/keep")).unwrap();
        fs::write(root.join("pnpm/keep/store"), b"warm").unwrap();
        let outside = dir.path().join("secret");
        fs::write(&outside, b"nope").unwrap();
        let err = apply_deletions(&root, std::slice::from_ref(&outside)).unwrap_err();
        assert!(matches!(err, CacheError::UnsafePath(_)));
        assert_eq!(fs::read(&outside).unwrap(), b"nope");

        let target = root.join("pnpm/keep");
        apply_deletions(&root, std::slice::from_ref(&target)).unwrap();
        assert!(!target.exists());
    }

    #[test]
    fn cannot_redirect_cleanup_into_a_live_cache_or_workspace() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        let live = root.join("repo-a/linux");
        fs::create_dir_all(live.join("pnpm")).unwrap();
        fs::write(live.join("pnpm/.minirunner-active"), b"job").unwrap();
        let alias = root.join("repo-a/macos");
        symlink(&live, &alias).unwrap();
        let work = root.join("repo-b/linux/_work");
        fs::create_dir_all(&work).unwrap();
        let records = scan_cache_dir(&root, &[]).unwrap();
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|r| r.locked));
        assert!(apply_deletions(&root, &[alias]).is_err());
        assert!(apply_deletions(&root, std::slice::from_ref(&work)).is_err());
        assert!(live.is_dir() && work.is_dir());
        let linked_root = dir.path().join("shortcut");
        symlink(&root, &linked_root).unwrap();
        assert!(scan_cache_dir(&linked_root, &[]).is_err());
    }

    #[test]
    fn scanner_classifies_and_locks_active_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pnpm/pkg")).unwrap();
        fs::write(root.join("pnpm/pkg/index"), b"12345").unwrap();
        fs::write(root.join("pnpm/pkg/.minirunner-active"), b"job").unwrap();
        fs::create_dir_all(root.join("cargo/registry")).unwrap();
        fs::write(root.join("cargo/registry/crate"), b"abc").unwrap();
        fs::create_dir_all(root.join("work/w1/_work")).unwrap();
        fs::write(root.join("work/w1/_work/job"), b"ephemeral").unwrap();

        let records = scan_cache_dir(root, &[]).unwrap();
        let pnpm = records
            .iter()
            .find(|record| record.kind == CacheKind::Pnpm)
            .unwrap();
        assert!(pnpm.locked);
        assert!(pnpm.size_bytes >= 5);
        assert!(records
            .iter()
            .any(|record| record.kind == CacheKind::Cargo && !record.locked));
        assert!(records
            .iter()
            .all(|record| !is_ephemeral_work_path(&record.path)));
        assert!(is_ephemeral_work_path(&root.join("work/w1/_work")));
    }
}
