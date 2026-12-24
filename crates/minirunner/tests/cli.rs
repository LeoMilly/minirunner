//! Exercise the shipped binary with a disposable HOME, no browser or credentials.
use minirunner_core::{config::Scope, manifest::generate_state, workflow, Config};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Repo(PathBuf);

impl Repo {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("minirunner-cli-{}", generate_state().unwrap()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        fs::create_dir(root.join("subdir")).unwrap();
        Self(root)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_minirunner"))
            .args(args)
            .env("HOME", &self.0)
            .current_dir(self.0.join("subdir"))
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let result = self.run(args);
        assert!(
            result.status.success(),
            "{:?} failed: {}",
            args,
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cleanup_has_no_setup_dependency_and_edits_only_enrolled_sources() {
    let repo = Repo::new();
    let path = repo.0.join(".config/minirunner/config.toml");
    assert!(repo.ok(&["cleanup", "--dry-run"]).contains("target 30 GiB"));
    assert!(!path.exists());
    fs::write(repo.0.join("subdir/Cargo.toml"), "[workspace]\n").unwrap();
    repo.ok(&["cleanup", "--add-project", "~/subdir"]);
    repo.ok(&["cleanup", "--add-ci", "web-ci"]);
    repo.ok(&["cleanup", "--threshold", "35"]);
    let cfg = Config::load_path(&path).unwrap();
    assert!(!cfg.onboarding_completed);
    assert_eq!(cfg.cache.cleanup_ci, ["web-ci"]);
    assert_eq!(cfg.cache.cleanup_projects, ["~/subdir"]);
    assert_eq!(cfg.cache.disk_free_watermark_gb, 35);
    assert!(!repo.run(&["cleanup", "--threshold", "12"]).status.success());
    assert!(!repo
        .run(&["cleanup", "--add-ci", "../outside-ci"])
        .status
        .success());
    assert_eq!(Config::load_path(&path).unwrap(), cfg);
    repo.ok(&["cleanup", "--disable"]);
    assert!(repo.ok(&["cleanup", "--apply"]).contains("Removed 0"));
    assert!(!Config::load_path(&path).unwrap().cache.auto_cleanup);
    repo.ok(&["cleanup", "--remove-project", "~/subdir"]);
    assert!(repo.0.join("subdir/Cargo.toml").is_file());
}

#[test]
fn cleanup_handles_next_xcode_and_native_runners_without_a_github_login() {
    let repo = Repo::new();
    let web = repo.0.join("subdir/package.json");
    fs::write(&web, r#"{"devDependencies":{"next":"16"}}"#).unwrap();
    let runner = repo.0.join("actions-runner");
    fs::create_dir_all(runner.join("_work")).unwrap();
    assert!(!repo
        .run(&["cleanup", "--add-runner", "~/actions-runner"])
        .status
        .success());
    fs::write(runner.join(".runner"), r#"{"workFolder":"_work"}"#).unwrap();
    repo.ok(&["cleanup", "--add-runner", "~/actions-runner"]);
    repo.ok(&["cleanup", "--xcode", "on"]);
    repo.ok(&["cleanup", "--add-project", "~/subdir"]);
    let preview = repo.ok(&["cleanup", "--dry-run"]);
    assert!(
        preview.contains("~/actions-runner")
            && preview.contains("Xcode")
            && preview.contains("~/subdir")
    );
    assert!(!repo
        .run(&["cleanup", "--add-project", "~/actions-runner/_work"])
        .status
        .success());
    repo.ok(&["cleanup", "--remove-project", "~/subdir"]);
    repo.ok(&["cleanup", "--remove-runner", "~/actions-runner"]);
    repo.ok(&["cleanup", "--xcode", "off"]);
    let cfg = Config::load_path(&repo.0.join(".config/minirunner/config.toml")).unwrap();
    assert!(!cfg.cache.has_local_sources());
    assert!(web.is_file() && runner.join(".runner").is_file());
}

#[test]
fn install_reuses_the_saved_engine_without_mutating_the_connection() {
    use minirunner_core::config::LinuxRuntime;

    let repo = Repo::new();
    let path = repo.0.join(".config/minirunner/config.toml");
    assert!(repo.ok(&["install", "--dry-run"]).contains("Colima"));
    assert!(!path.exists());

    let mut cfg = Config::default();
    for runtime in LinuxRuntime::ALL {
        cfg.runners.linux_runtime = runtime;
        cfg.save_to_path(&path).unwrap();
        let original = fs::read(&path).unwrap();
        assert!(repo
            .ok(&["install", "--dry-run"])
            .contains(runtime.display_name()));
        assert!(repo
            .ok(&["install", "--runtime", "orbstack", "--dry-run"])
            .contains("OrbStack"));
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    fs::write(&path, "[runners").unwrap();
    assert!(!repo.run(&["install", "--dry-run"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), "[runners");
}

#[test]
fn help_and_preview_are_side_effect_free() {
    let repo = Repo::new();
    assert!(repo.ok(&["--help"]).contains("connect"));
    assert!(repo.ok(&["public-app", "--help"]).contains("--check"));
    assert!(!repo
        .run(&["public-app", "--check", "https://example.com/apps/other"])
        .status
        .success());
    let personal = repo.ok(&["public-app"]);
    assert!(personal.starts_with("https://github.com/settings/apps/new?"));
    assert!(personal.contains("public=true"));
    let org = repo.ok(&["public-app", "--org", "acme"]);
    assert!(org.starts_with("https://github.com/organizations/acme/settings/apps/new?"));
    assert!(org.contains("public=true") && org.contains("webhook_active=false"));
    assert!(!repo
        .run(&["public-app", "--org", "../other"])
        .status
        .success());
    assert!(repo.ok(&["connect", "--help"]).contains("--public-app"));
    let team = repo.ok(&["team", "--org", "acme"]);
    assert!(team.starts_with("https://github.com/organizations/acme/settings/apps/new?"));
    for field in [
        "webhook_active=false",
        "public=false",
        "actions=read",
        "administration=write",
        "organization_administration=read",
        "variables=write",
    ] {
        assert!(team.contains(field));
    }
    assert!(!repo.run(&["team", "--org", "bad/org"]).status.success());
    assert!(repo.ok(&["connect", "--help"]).contains("Keychain"));
    let help = repo.ok(&["connect", "--help"]);
    assert!(help.contains("By default, create a private GitHub App"));
    assert!(help.contains("--shared"));
    assert!(help.contains("--fixed OWNER/REPO") && help.contains("gh auth login"));
    assert!(help.contains("--count N") && help.contains("default 2"));
    assert!(help.contains("--app"));
    assert!(help.contains("--runtime colima|orbstack|docker"));
    assert!(repo
        .ok(&["install", "--help"])
        .contains("brew install --cask orbstack"));
    assert!(repo.ok(&["standby", "--help"]).contains("Worker"));
    assert!(!repo.run(&["standby", "enable"]).status.success());
    assert!(repo.ok(&["init", "--help"]).contains("--router"));
    let c = Config::default();
    for (mode, file) in [
        ("--auto", workflow::starter(&c, true)),
        ("--local", workflow::starter(&c, false)),
        ("--router", workflow::auto_router(&c)),
    ] {
        assert_eq!(repo.ok(&["init", "--print", mode]), file);
    }
    assert!(!repo.0.join(".github").exists());
    assert!(!repo.0.join(".config").exists());
}

#[test]
fn init_from_subdirectory_is_repeatable_and_preserves_edits() {
    let repo = Repo::new();
    assert!(repo.ok(&["init"]).contains("Created"));
    let path = repo.0.join(workflow::PATH);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        workflow::starter(&Config::default(), false)
    );
    assert!(repo.ok(&["init"]).contains("Already configured"));
    fs::write(&path, "custom workflow").unwrap();
    assert!(!repo.run(&["init", "--auto"]).status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), "custom workflow");
    let out = repo.ok(&["init", "--router"]);
    assert!(out.contains("needs.route.outputs.runner"));
    assert_eq!(
        fs::read_to_string(repo.0.join(workflow::ROUTER_PATH)).unwrap(),
        workflow::AUTO
    );
}

#[test]
fn unsafe_paths_and_conflicting_options_fail_closed() {
    let repo = Repo::new();
    for args in [
        vec!["init", "--auto", "--local"],
        vec!["init", "--router", "--auto"],
        vec!["init", "--overwrite"],
        vec!["connect", "--org", "../x"],
        vec!["connect", "--runtime"],
        vec!["connect", "--runtime", "remote"],
        vec!["connect", "--runtime", "orbstack", "--runtime", "docker"],
        vec!["install", "--runtime", "unknown"],
        vec!["install", "--dry-run", "--dry-run"],
        vec!["install", "--runtime"],
        vec!["install", "--runtime", "orbstack", "--runtime", "colima"],
        vec!["connect", "--fixed"],
        vec!["connect", "--count", "4"],
        vec!["connect", "--fixed", "org/project", "--count"],
        vec!["connect", "--fixed", "org/project", "--count", "0"],
        vec!["connect", "--fixed", "org/project", "--count", "9"],
        vec!["connect", "--fixed", "org/project", "--count", "2.5"],
        vec![
            "connect",
            "--fixed",
            "org/project",
            "--count",
            "1",
            "--count",
            "2",
        ],
        vec!["connect", "--fixed", "org/.."],
        vec!["connect", "--fixed", "org/project", "--pool"],
        vec!["connect", "--auto", "--fixed", "org/project"],
        vec!["connect", "--fixed", "org/project", "--app", "runner"],
        vec!["connect", "--fixed", "org/project", "--org", "org"],
        vec!["connect", "--fixed", "org/project", "--shared"],
        vec!["connect", "--app", "https://other.invalid/apps/name"],
        vec!["connect", "--app", "acme-ci", "--app", "other"],
        vec!["connect", "--app"],
        vec!["connect", "--shared", "--org", "acme"],
        vec!["connect", "--shared", "--pool"],
        vec!["connect", "--shared", "--auto"],
        vec!["connect", "--shared", "--shared"],
        vec!["connect", "--shared", "--app", "acme-ci"],
        vec!["connect", "--shared", "--public-app", "acme-ci"],
        vec!["connect", "--public-app"],
        vec!["connect", "--public-app", "https://evil.invalid/apps/name"],
        vec!["connect", "--public-app", "ci", "--app", "team"],
        vec!["connect", "--public-app", "ci", "--org", "acme"],
        vec!["connect", "--public-app", "ci", "--auto"],
        vec!["connect", "--public-app", "ci", "--pool"],
    ] {
        assert!(!repo.run(&args).status.success());
    }
    fs::remove_dir(repo.0.join(".git")).unwrap();
    assert!(!repo.run(&["init"]).status.success());
    fs::write(repo.0.join(".git"), "gitdir: ../worktrees/test").unwrap();
    std::os::unix::fs::symlink(repo.0.join("subdir"), repo.0.join(".github")).unwrap();
    assert!(!repo.run(&["init"]).status.success());
    assert!(!repo.0.join("subdir/workflows").exists());
    fs::remove_file(repo.0.join(".github")).unwrap();
    fs::create_dir_all(repo.0.join(".github/workflows")).unwrap();
    let custom = repo.0.join("custom.yml");
    fs::write(&custom, "keep me").unwrap();
    std::os::unix::fs::symlink(&custom, repo.0.join(workflow::PATH)).unwrap();
    assert!(!repo.run(&["init"]).status.success());
    assert_eq!(fs::read_to_string(custom).unwrap(), "keep me");
}

#[test]
fn saved_auto_and_custom_label_are_used_without_reading_credentials() {
    let repo = Repo::new();
    let mut cfg = Config::default();
    cfg.github.scope = Scope::Repo;
    cfg.github.target = "acme/web".into();
    cfg.github.repositories = vec![cfg.github.target.clone()];
    cfg.router.github_auto = true;
    cfg.providers[0].label = "studio-ci".into();
    let path = repo.0.join(".config/minirunner/config.toml");
    cfg.save_to_path(&path).unwrap();
    assert_eq!(repo.ok(&["init", "--print"]), workflow::starter(&cfg, true));
    assert_eq!(
        repo.ok(&["init", "--print", "--local"]),
        workflow::starter(&cfg, false)
    );
    let router = repo.ok(&["init", "--router", "--print"]);
    assert!(router.contains("studio-ci"));
    assert!(!router.contains("minirunner-linux"));
}

#[test]
fn pool_generates_one_job_and_allows_a_local_override() {
    let repo = Repo::new();
    let pool = repo.ok(&["init", "--pool", "--print"]);
    assert_eq!(pool, include_str!("../../../examples/free-pool.yml"));
    assert!(pool.contains(workflow::POOL_LINE));
    assert_eq!(pool.matches("runs-on:").count(), 1);
    for forbidden in [
        "  route:",
        "needs:",
        "ubuntu-slim",
        "secrets.",
        "uses:",
        "checkout",
    ] {
        assert!(!pool.contains(forbidden));
    }
    assert!(!repo.run(&["init", "--pool", "--auto"]).status.success());
    assert!(!repo.run(&["connect", "--pool", "--auto"]).status.success());
    let mut cfg = Config::default();
    cfg.github.scope = Scope::Repo;
    cfg.github.target = "acme/web".into();
    cfg.github.repositories = vec![cfg.github.target.clone()];
    cfg.github.app_organization = Some(true);
    cfg.router.free_pool = Some(minirunner_core::config::FreePool::for_owner(true));
    let path = repo.0.join(".config/minirunner/config.toml");
    cfg.save_to_path(&path).unwrap();
    assert_eq!(repo.ok(&["init", "--print"]), pool);
    let local = repo.ok(&["init", "--local", "--print"]);
    assert!(local.contains("runs-on: minirunner-linux") && !local.contains("vars."));
    cfg.onboarding_completed = true;
    cfg.github.app_id = "123".into();
    cfg.github.installation_id = "456".into();
    cfg.github.key_slot = "a".repeat(32);
    cfg.save_to_path(&path).unwrap();
    let standby = repo.ok(&["standby", "config"]);
    for property in [
        "MR_APP_ID",
        "MR_OWNER",
        "MR_REPOSITORIES",
        "MR_INSTALLATION_ID",
        "minirunner-standby-acme",
        "123",
        "456",
        "web",
    ] {
        assert!(standby.contains(property));
    }
    assert!(!standby.contains("PRIVATE_KEY") && !standby.contains(&cfg.github.key_slot));
    assert!(!standby.contains("client_secret"));
    cfg.github.app_organization = Some(false);
    cfg.router.free_pool = Some(Default::default());
    cfg.save_to_path(&path).unwrap();
    let personal = repo.ok(&["init", "--print"]);
    assert!(personal.contains("runs-on: self-hosted") && !personal.contains("vars."));
}

#[test]
fn fixed_connection_generates_plain_self_hosted_workflow() {
    let repo = Repo::new();
    let registrations = minirunner_core::fixed::Registrations {
        sharing: None,
        repository_id: 91,
        slots: (1..=5)
            .map(|n| minirunner_core::fixed::Identity {
                key: format!("{n:032x}"),
                runner_id: n,
            })
            .collect(),
    };
    let config = minirunner_core::fixed::configuration(
        &Config::default(),
        "acme/web",
        registrations,
        minirunner_core::config::LinuxRuntime::Colima,
        2,
    )
    .unwrap();
    config
        .save_to_path(&repo.0.join(".config/minirunner/config.toml"))
        .unwrap();
    let contents = repo.ok(&["init", "--print"]);
    assert!(contents.contains("runs-on: self-hosted\n"));
    assert!(!contents.contains("vars.") && !contents.contains("needs:"));
    assert_eq!(contents, repo.ok(&["init", "--print", "--local"]));
}

#[test]
fn orbstack_is_selectable_before_any_interactive_setup() {
    for setup in [
        &["--pool"][..],
        &["--fixed", "acme/web", "--count", "2"],
        &["--fixed-org", "acme", "--group", "Mac pool"],
    ] {
        let repo = Repo::new();
        let mut args = vec!["connect", "--runtime", "orbstack"];
        args.extend_from_slice(setup);
        let run = repo.run(&args);
        assert!(!run.status.success());
        assert!(String::from_utf8_lossy(&run.stderr).contains("interactive terminal"));
    }
}

#[test]
fn fixed_count_is_an_explicit_validated_option_for_interactive_setup() {
    for n in ["1", "2", "8"] {
        let repo = Repo::new();
        let run = repo.run(&["connect", "--count", n, "--fixed", "acme/web"]);
        assert!(!run.status.success());
        assert!(String::from_utf8_lossy(&run.stderr).contains("interactive terminal"));
    }
    for n in ["0", "9", "-1", "1.5", "4294967296"] {
        let repo = Repo::new();
        let run = repo.run(&["connect", "--fixed", "acme/web", "--count", n]);
        assert!(!run.status.success());
        assert!(String::from_utf8_lossy(&run.stderr).contains("between 1 and 8"));
        assert!(!repo.0.join(".config/minirunner/config.toml").exists());
    }
}

#[test]
fn shared_fixed_flags_require_explicit_scope_review_and_refuse_conflicting_modes() {
    let repo = Repo::new();
    let help = repo.ok(&["connect", "--help"]);
    assert!(
        help.contains("--fixed-org")
            && help.contains("--group")
            && help.contains("concurrent Linux runners")
    );
    for args in [
        &["connect", "--fixed", "acme/web,acme/api", "--count", "2"][..],
        &[
            "connect",
            "--fixed-org",
            "acme",
            "--group",
            "Mac pool",
            "--count",
            "1",
        ],
    ] {
        let result = repo.run(args);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("interactive terminal"));
    }
    for args in [
        &["connect", "--fixed", "acme/web,acme/web"][..],
        &["connect", "--fixed-org", "acme"],
        &[
            "connect",
            "--fixed-org",
            "acme",
            "--group",
            "Mac pool",
            "--pool",
        ],
        &[
            "connect",
            "--fixed-org",
            "acme",
            "--group",
            "Mac pool",
            "--fixed",
            "acme/a",
        ],
        &["connect", "--fixed", "acme/a", "--group", "Mac pool"],
        &["connect", "--fixed-org", "acme/web", "--group", "Mac pool"],
    ] {
        let result = repo.run(args);
        assert!(!result.status.success());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("interactive terminal"));
    }
}
