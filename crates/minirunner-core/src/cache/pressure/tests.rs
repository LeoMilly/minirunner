use super::*;
use std::os::unix::fs::symlink;
use std::time::{Duration, SystemTime};
use tempfile::tempdir;

fn config() -> CacheConfig {
    CacheConfig {
        cleanup_projects: vec!["~/dev/project".into()],
        cleanup_ci: vec!["demo-ci".into()],
        ..Default::default()
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + MIN_AGE
        + 60
}

fn write(root: &Path, path: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"test cache").unwrap();
    path
}

fn make_cargo(home: &Path) -> PathBuf {
    let root = home.join("dev/project");
    write(&root, "Cargo.toml");
    write(&root, "target/debug/.cargo-lock");
    fs::write(root.join("target/CACHEDIR.TAG"), CARGO_TAG).unwrap();
    write(&root, "target/debug/build/app/objects");
    root.join("target/debug/build")
}

fn next(home: &Path, pr: &str) -> PathBuf {
    let path = home
        .join("Library/Caches/demo-ci/next")
        .join(pr)
        .join("a".repeat(64));
    write(&path, "webpack/bundle");
    path
}

#[test]
fn disabled_or_healthy_does_no_tree_work() {
    let mut c = config();
    let absent = Path::new("/missing-home");
    assert!(sweep(
        &c,
        absent,
        now(),
        true,
        || Ok(gb_to_bytes(30.)),
        |_| panic!()
    )
    .unwrap()
    .paths
    .is_empty());
    c.auto_cleanup = false;
    assert!(sweep(&c, absent, now(), true, || panic!(), |_| panic!())
        .unwrap()
        .paths
        .is_empty());
}

#[test]
fn malformed_sources_fail_before_disk_access() {
    let mut c = config();
    for path in [
        "~",
        "~/",
        "~/dev/../secret",
        "~/Downloads/app",
        "~/dev/*",
        "/Users/joe",
        "~/dev/_work/project",
        "~//foo",
    ] {
        c.cleanup_projects = vec![path.into()];
        assert!(validate_sources(&c).is_err(), "{path}");
    }
    c.cleanup_projects.clear();
    for name in ["../demo-ci", "*/foo-ci", ".secrets-ci", "other", ""] {
        c.cleanup_ci = vec![name.into()];
        assert!(validate_sources(&c).is_err());
    }
}

#[test]
fn preview_is_read_only_and_actual_space_stops_deletion() {
    let home = tempdir().unwrap();
    let first = next(home.path(), "pr-1").canonicalize().unwrap();
    let second = make_cargo(home.path()).canonicalize().unwrap();
    File::open(second.join("app/objects"))
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(10))
        .unwrap();
    let c = config();
    let preview = sweep(&c, home.path(), now(), false, || Ok(0), |_| Ok(true)).unwrap();
    assert_eq!(preview.paths, vec![first.clone(), second.clone()]);
    assert!(first.exists() && second.exists());
    let applied = sweep(
        &c,
        home.path(),
        now(),
        true,
        || Ok(if first.exists() { 0 } else { gb_to_bytes(30.) }),
        |_| Ok(true),
    )
    .unwrap();
    assert_eq!(applied.paths, vec![first]);
    assert!(second.exists());
}

#[test]
fn only_known_build_subtrees_and_ci_shapes_are_eligible() {
    let home = tempdir().unwrap();
    let root = home.path();
    let cargo = make_cargo(root);
    let project = root.join("dev/project");
    write(&project, "pubspec.yaml");
    write(&project, ".metadata");
    let flutter = write(&project, "build/test_cache/build/objects");
    let gradle = write(&project, "build/app/intermediates/objects");
    let release = write(&project, "target/release/MiniRunner.dmg");
    let archive = write(&project, "build/testflight/app.xcarchive/info");
    let photo = write(&project, "build/photos/trip.jpg");
    let unknown = next(root, "pr-not-a-number");
    let wrong_key = write(root, "Library/Caches/demo-ci/next/pr-2/review/output");
    let other = write(root, "Library/Caches/other-ci/pnpm-store/v10/files/blob");
    let next = next(root, "pr-123");
    let store = root.join("Library/Caches/demo-ci/pnpm-store/v10");
    write(&store, "index/x");
    write(&store, "files/x");
    let r = sweep(&config(), root, now(), true, || Ok(0), |_| Ok(true)).unwrap();
    assert_eq!(r.paths.len(), 5);
    for removed in [cargo, flutter, gradle, next, store] {
        assert!(!removed.exists(), "{}", removed.display());
    }
    for kept in [release, archive, photo, unknown, wrong_key, other] {
        assert!(kept.exists(), "{}", kept.display());
    }
}

#[test]
fn active_build_changed_during_scan_and_new_files_are_protected() {
    let home = tempdir().unwrap();
    let root = home.path();
    let cargo = make_cargo(root);
    let lock = File::open(cargo.parent().unwrap().join(".cargo-lock")).unwrap();
    lock.try_lock().unwrap();
    let run = || sweep(&config(), root, now(), true, || Ok(0), |_| Ok(true)).unwrap();
    assert!(run().deferred);
    drop(lock);
    assert!(
        sweep(&config(), root, now(), true, || Ok(0), |_| Ok(false))
            .unwrap()
            .deferred
    );
    assert!(sweep(
        &config(),
        root,
        now() - MIN_AGE,
        true,
        || Ok(0),
        |_| Ok(true)
    )
    .unwrap()
    .paths
    .is_empty());
    let r = sweep(
        &config(),
        root,
        now(),
        true,
        || Ok(0),
        |path| {
            write(path, "app/.minirunner-active");
            Ok(true)
        },
    )
    .unwrap();
    assert!(r.paths.is_empty() && r.deferred);
    assert!(cargo.exists());
    assert!(run().paths.is_empty());
}

#[test]
fn never_follow_links_or_guess_cargo_roots() {
    let home = tempdir().unwrap();
    let root = home.path();
    let cargo = make_cargo(root);
    fs::write(
        root.join("dev/project/target/CACHEDIR.TAG"),
        b"unrecognized",
    )
    .unwrap();
    let link = next(root, "pr-1");
    symlink(&cargo, link.join("alias")).unwrap();
    let pr = root.join("Library/Caches/demo-ci/next/pr-2");
    symlink(link.parent().unwrap(), pr).unwrap();
    let r = sweep(&config(), root, now(), true, || Ok(0), |_| Ok(true)).unwrap();
    assert!(r.paths.is_empty());
    assert!(cargo.exists() && link.exists());
}

#[test]
fn no_deletion_if_measurement_or_activity_probe_fails() {
    let home = tempdir().unwrap();
    let cargo = make_cargo(home.path());
    assert!(sweep(
        &config(),
        home.path(),
        now(),
        true,
        || Err(io::Error::other("unavailable")),
        |_| Ok(true)
    )
    .is_err());
    assert!(sweep(
        &config(),
        home.path(),
        now(),
        true,
        || Ok(0),
        |_| Err(io::Error::other("busy"))
    )
    .is_err());
    assert!(cargo.exists());
}

fn git(root: &Path, args: &[&str]) {
    let status = std::process::Command::new("/usr/bin/git")
        .current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .status()
        .unwrap();
    assert!(status.success());
}

fn next_project(root: &Path) {
    write(root, "package.json");
    fs::write(
        root.join("package.json"),
        br#"{"dependencies":{"next":"16"}}"#,
    )
    .unwrap();
    fs::write(root.join(".gitignore"), ".next/\nnode_modules/\n").unwrap();
    git(root, &["init", "-q"]);
    git(root, &["add", "package.json", ".gitignore"]);
    write(root, ".next/build-manifest.json");
}

#[test]
fn next_and_flutter_only_clear_generated_output_of_enrolled_projects() {
    let home = tempdir().unwrap();
    let root = home.path().join("dev/project");
    next_project(&root);
    next_project(&home.path().join("dev/another"));
    let dep = write(&root, "node_modules/next/index.js");
    let external = write(home.path(), "outside/data");
    symlink(&external, root.join(".next/link")).unwrap();
    let run = |apply| sweep(&config(), home.path(), now(), apply, || Ok(0), |_| Ok(true)).unwrap();
    assert_eq!(run(false).paths.len(), 1);
    assert!(root.join(".next/link").exists());
    assert_eq!(run(true).paths.len(), 1);
    assert!(dep.exists() && external.exists() && !root.join(".next").exists());
    assert!(home.path().join("dev/another/.next").exists());
    write(&root, ".next/unknown.txt");
    assert!(run(true).paths.is_empty());

    let flutter = home.path().join("dev/mobile");
    write(&flutter, "pubspec.yaml");
    write(&flutter, ".metadata");
    let config_file = write(&flutter, ".dart_tool/package_config.json");
    let output = write(&flutter, ".dart_tool/flutter_build/hash/kernel");
    let mut c = config();
    c.cleanup_projects = vec!["~/dev/mobile".into()];
    assert_eq!(
        sweep(&c, home.path(), now(), true, || Ok(0), |_| Ok(true))
            .unwrap()
            .paths
            .len(),
        1
    );
    assert!(config_file.exists() && !output.exists());
}

#[test]
fn next_preserves_tracked_files_secrets_and_symlinked_roots() {
    let home = tempdir().unwrap();
    let root = home.path().join("dev/project");
    next_project(&root);
    let run = || sweep(&config(), home.path(), now(), true, || Ok(0), |_| Ok(true)).unwrap();
    let env = write(&root, ".next/.env.production");
    assert!(run().paths.is_empty() && env.exists());
    fs::remove_file(env).unwrap();
    let tracked = write(&root, ".next/user.txt");
    git(&root, &["add", "-f", ".next/user.txt"]);
    assert!(run().paths.is_empty() && tracked.exists());
    let outside = home.path().join("outside");
    fs::rename(root.join(".next"), &outside).unwrap();
    symlink(&outside, root.join(".next")).unwrap();
    assert!(run().paths.is_empty() && outside.join("user.txt").exists());
}

#[test]
fn runner_requires_checkout_layout_opt_in_and_a_week_of_inactivity() {
    let home = tempdir().unwrap();
    let root = home.path().join("actions-runner");
    let repo = root.join("_work/site/site");
    next_project(&repo);
    fs::write(
        root.join(".runner"),
        b"\xef\xbb\xbf{\"workFolder\":\"_work\"}",
    )
    .unwrap();
    assert!(is_native_runner(&root));
    let tool = write(&root, "_work/_tool/node_modules/keep");
    let source = write(&repo, "src/main.ts");
    let secret = write(&root, ".credentials");
    write(&repo, "pnpm-lock.yaml");
    write(&repo, "node_modules/.modules.yaml");
    let dep = write(&repo, "node_modules/.pnpm/next/dist/server.js");
    symlink(".pnpm/next", repo.join("node_modules/next")).unwrap();
    let now_week = now() + WORKSPACE_MIN_AGE;
    let run = |c: &CacheConfig, t| sweep(c, home.path(), t, true, || Ok(0), |_| Ok(true)).unwrap();
    let mut c = CacheConfig::default();
    assert!(run(&c, now_week).paths.is_empty());
    c.cleanup_runners = vec!["~/actions-runner".into()];
    assert!(run(&c, now()).paths.is_empty());
    let fetch = write(&repo, ".git/FETCH_HEAD");
    File::open(&fetch)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(now_week - 60))
        .unwrap();
    assert!(run(&c, now_week).paths.is_empty());
    fs::remove_file(fetch).unwrap();
    let active = write(&root, "_work/site/.minirunner-active");
    assert!(run(&c, now_week).paths.is_empty());
    fs::remove_file(active).unwrap();
    assert_eq!(run(&c, now_week).paths.len(), 2);
    assert!(source.exists() && secret.exists() && tool.exists());
    assert!(!repo.join(".next").exists() && !dep.exists());
    assert!(repo.join(".git/index").exists() && root.join(".runner").exists());
}

#[test]
fn xcode_is_opt_in_and_leaves_products_archives_and_sources() {
    let home = tempdir().unwrap();
    let derived = home.path().join("Library/Developer/Xcode/DerivedData");
    let project = derived.join(format!("App-{}", "a".repeat(28)));
    write(&project, "info.plist");
    let cache = write(&derived, "ModuleCache.noindex/Swift.pcm");
    let index = write(&project, "Index.noindex/records");
    let objects = write(&project, "Build/Intermediates.noindex/Objects/file.o");
    let product = write(&project, "Build/Products/Release/App");
    let package = write(&project, "SourcePackages/checkouts/private/source.swift");
    let unknown = write(&derived, "photos/Build/Intermediates.noindex/photo.jpg");
    let archive = write(
        home.path(),
        "Library/Developer/Xcode/Archives/App.xcarchive/app",
    );
    let run = |c: &CacheConfig| sweep(c, home.path(), now(), true, || Ok(0), |_| Ok(true)).unwrap();
    let mut c = CacheConfig::default();
    assert!(run(&c).paths.is_empty());
    c.cleanup_xcode = true;
    assert_eq!(run(&c).paths.len(), 3);
    assert!(!cache.exists() && !objects.exists() && !index.exists());
    assert!(product.exists() && package.exists() && archive.exists() && unknown.exists());
}
