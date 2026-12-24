//! Discover exact, reproducible outputs inside opted-in roots.
use super::{plain_file, real_dir, WORKSPACE_MIN_AGE};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

fn manifest(path: &Path) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    // The native GitHub listener writes a UTF-8 BOM on some versions.
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

pub fn is_next_project(root: &Path) -> bool {
    manifest(&root.join("package.json")).is_some_and(|pkg| {
        ["dependencies", "devDependencies"].iter().any(|key| {
            pkg[*key]["next"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty())
        })
    })
}

pub(super) fn next_build(root: &Path, dev: u64, paths: &mut Vec<PathBuf>) {
    let next = root.join(".next");
    if !real_dir(&next, dev) || !is_next_project(root) {
        return;
    }
    // A plain directory named .next is not sufficient evidence.
    if plain_file(&next.join("build-manifest.json"))
        || (real_dir(&next.join("dev"), dev) && plain_file(&next.join("dev/build-manifest.json")))
        || (real_dir(&next.join("types"), dev)
            && (plain_file(&next.join("types/routes.d.ts"))
                || plain_file(&next.join("types/validator.ts"))))
    {
        paths.push(next);
    }
}

pub fn is_native_runner(root: &Path) -> bool {
    // The home itself may have a system alias (e.g. /var on macOS). Neither
    // the registered runner nor its work directory may be a link.
    let Ok(meta) = root.symlink_metadata() else {
        return false;
    };
    meta.is_dir()
        && root
            .canonicalize()
            .is_ok_and(|p| real_dir(&p.join("_work"), meta.dev()))
        && manifest(&root.join(".runner")).is_some_and(|r| r["workFolder"] == "_work")
}

fn idle_checkout(repo: &Path, dev: u64, now: u64) -> bool {
    let git = repo.join(".git");
    if !real_dir(&git, dev) || !plain_file(&git.join("index")) {
        return false;
    }
    // actions/checkout may reuse an unchanged dependency tree for a fresh job.
    ["index", "HEAD", "FETCH_HEAD"]
        .iter()
        .all(|name| match git.join(name).symlink_metadata() {
            Ok(m) => {
                m.is_file()
                    && m.modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .is_some_and(|t| now.saturating_sub(t.as_secs()) >= WORKSPACE_MIN_AGE)
            }
            Err(e) => *name != "index" && e.kind() == io::ErrorKind::NotFound,
        })
}

pub(super) fn runner_workspaces(
    root: &Path,
    dev: u64,
    now: u64,
    paths: &mut Vec<PathBuf>,
) -> io::Result<()> {
    if !real_dir(root, dev) || !is_native_runner(root) {
        return Ok(());
    }
    // Only the default _work/repo/repo checkout, never _tool, _actions or a
    // custom checkout location. Ignore any paths specified by a workflow.
    for entry in fs::read_dir(root.join("_work"))? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b"_")
            || name.as_encoded_bytes().starts_with(b".")
            || !real_dir(&entry.path(), dev)
        {
            continue;
        }
        let repo = entry.path().join(name);
        if !real_dir(&repo, dev) || !idle_checkout(&repo, dev, now) {
            continue;
        }
        next_build(&repo, dev, paths);
        let modules = repo.join("node_modules");
        if plain_file(&repo.join("package.json"))
            && plain_file(&repo.join("pnpm-lock.yaml"))
            && real_dir(&modules, dev)
            && plain_file(&modules.join(".modules.yaml"))
            && real_dir(&modules.join(".pnpm"), dev)
        {
            paths.push(modules);
        }
    }
    Ok(())
}

pub(super) fn xcode(home: &Path, dev: u64, paths: &mut Vec<PathBuf>) -> io::Result<()> {
    let root = home.join("Library/Developer/Xcode/DerivedData");
    if !real_dir(&root, dev) {
        return Ok(());
    }
    for name in [
        "CompilationCache.noindex",
        "ModuleCache.noindex",
        "SDKExplicitPrecompiledModules",
        "SDKStatCaches.noindex",
    ] {
        paths.push(root.join(name));
    }
    for dir in fs::read_dir(root)? {
        let dir = dir?.path();
        let known = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.rsplit_once('-'))
            .is_some_and(|(name, hash)| {
                !name.is_empty() && hash.len() == 28 && hash.bytes().all(|b| b.is_ascii_lowercase())
            });
        if !known || !real_dir(&dir, dev) || !plain_file(&dir.join("info.plist")) {
            continue;
        }
        paths.push(dir.join("Index.noindex"));
        if real_dir(&dir.join("Build"), dev) {
            paths.push(dir.join("Build/Intermediates.noindex"));
        }
    }
    Ok(())
}

// A matching .gitignore alone can hide a tracked child added with git add -f.
// Read the index too. Never run the checkout's hooks, helpers or fsmonitor.
pub(super) fn git_allows(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let (root, output) = if path.ends_with(".dart_tool/flutter_build") {
        let Some(project) = parent.parent() else {
            return false;
        };
        (project, ".dart_tool/flutter_build")
    } else if path.ends_with(".next") {
        (parent, ".next")
    } else if path.ends_with("node_modules") {
        (parent, "node_modules")
    } else {
        return true;
    };
    // Allow non-Git projects explicitly added by the user.
    if !parent.ancestors().any(|p| {
        !p.join(".git")
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }) {
        return !path.ends_with("node_modules");
    }
    let git = |args: &[&str]| {
        Command::new("/usr/bin/git")
            .current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .arg(output)
            .output()
    };
    git(&["check-ignore", "-q", "--"]).is_ok_and(|o| o.status.success())
        && git(&["ls-files", "-z", "--"]).is_ok_and(|o| o.status.success() && o.stdout.is_empty())
}
