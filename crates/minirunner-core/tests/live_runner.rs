//! Opt-in integration test for a dedicated private repository with smoke.yml.
//! Only run this against a repository whose workflows and writers you trust.
use minirunner_core::{
    config::{Config, LinuxRuntime, ProviderKind, Scope},
    engine::lifecycle::{cycle, Fleet},
    github::{GithubClient, GithubEndpoint, ReqwestTransport},
    monitor::Sample,
    runner::{CommandSpawner, OnDemandJit, WorkerState},
    timeutil::now_unix,
};
use serde_json::Value;
use std::{collections::BTreeSet, process::Command, sync::Mutex, time::Duration};

mod support;

fn gh(path: &str, args: &[&str]) -> String {
    let result = Command::new("gh")
        .args([
            "api",
            "--hostname",
            "github.com",
            "-H",
            "X-GitHub-Api-Version: 2026-03-10",
            path,
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "gh api {path} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn read(path: &str) -> Value {
    serde_json::from_str(&gh(path, &[])).unwrap()
}

fn verify_workflow(target: &str) -> String {
    let repo = read(&format!("repos/{target}"));
    assert_eq!(repo["private"], true);
    assert_eq!(repo["visibility"], "private");
    assert_eq!(repo["full_name"].as_str(), Some(target));
    let actual = gh(
        &format!("repos/{target}/contents/.github/workflows/smoke.yml"),
        &["-H", "Accept: application/vnd.github.raw+json"],
    );
    let expected = include_str!("../../../examples/smoke.yml");
    // Earlier copies hardcoded the workspace for the single test repository.
    let name = target.split_once('/').unwrap().1;
    let old = expected.replace(
        r#"          repo="${GITHUB_REPOSITORY#*/}"
          test "$GITHUB_WORKSPACE" = "/home/runner/_work/$repo/$repo""#,
        &format!(r#"          test "$GITHUB_WORKSPACE" = /home/runner/_work/{name}/{name}"#),
    );
    assert!(
        actual.trim() == expected.trim() || actual.trim() == old.trim(),
        "Review the smoke workflow before dispatching. Expected examples/smoke.yml."
    );
    assert_eq!(
        read(&format!("repos/{target}/actions/runners"))["total_count"],
        0
    );
    for status in ["queued", "in_progress", "waiting"] {
        assert_eq!(
            read(&format!("repos/{target}/actions/runs?status={status}"))["total_count"],
            0,
            "The smoke repository must be idle"
        );
    }
    repo["default_branch"].as_str().unwrap().into()
}

#[tokio::test]
#[ignore = "requires a dedicated private smoke repository, GitHub CLI and a local container runtime"]
async fn live_ephemeral_runner() {
    let target = std::env::var("MINIRUNNER_TEST_REPO").expect("MINIRUNNER_TEST_REPO");
    assert!(minirunner_core::config::github_target_error(Scope::Repo, &target).is_none());
    let count: u32 = std::env::var("MINIRUNNER_TEST_JOBS")
        .unwrap_or_else(|_| "1".into())
        .parse()
        .unwrap();
    assert!((1..=2).contains(&count));
    let (runtime, temp) = support::environment();
    let auth = Command::new("gh")
        .args(["auth", "token", "--hostname", "github.com"])
        .output()
        .unwrap();
    assert!(auth.status.success());
    let token = zeroize::Zeroizing::new(String::from_utf8(auth.stdout).unwrap());
    let api = || {
        GithubClient::new(
            ReqwestTransport::new(token.trim()).unwrap(),
            GithubEndpoint::new(Scope::Repo, &target),
            2000.,
        )
    };
    let root = temp.path().canonicalize().unwrap();
    let mut config = Config::default();
    config.github.scope = Scope::Repo;
    config.github.target = target.clone();
    config.github.repositories = vec![target.clone()];
    config.runners.linux_runtime = runtime;
    config.runners.container_memory_gb = 2;
    config.runners.node_max_old_space_mb = 1024;
    config.runners.max_concurrent = count;
    config.runners.max_idle = count;
    config.cache.root_dir = root.join("cache").display().to_string();
    config.onboarding_completed = true;
    config
        .providers
        .iter_mut()
        .find(|p| p.kind == ProviderKind::Local)
        .unwrap()
        .label = "minirunner-e2e".into();
    let open = || {
        Mutex::new(
            Fleet::new(
                config.clone(),
                CommandSpawner::default(),
                OnDemandJit,
                root.join("work"),
            )
            .unwrap(),
        )
    };
    let mut fleet = open();
    let mut owner = fleet.lock().unwrap().acquire().unwrap();
    // Reuse the same production client for the private-repository check before dispatch.
    api().private_group().await.unwrap();
    let branch = verify_workflow(&target);
    cycle(&fleet, &config, Ok(api()), Sample::healthy(now_unix()))
        .await
        .unwrap();
    {
        let engine = fleet.lock().unwrap();
        let snap = engine.snapshot();
        assert!(engine.workers().is_empty());
        assert_eq!(snap.last_error, None);
        assert_eq!(snap.local_queued, Some(0));
        assert_eq!(snap.hosted_jobs, Some(Default::default()));
    }
    // Keep the test root on interruption so live jobs never lose their mounts.
    let _ = temp.keep();
    eprintln!("test root {}", root.display());
    let mut runs = Vec::new();
    for _ in 0..count {
        let response: Value = serde_json::from_str(&gh(
            &format!("repos/{target}/actions/workflows/smoke.yml/dispatches"),
            &["-X", "POST", "-f", &format!("ref={branch}")],
        ))
        .unwrap();
        eprintln!("Dispatched {}", response["html_url"]);
        runs.push(response["workflow_run_id"].as_u64().unwrap());
    }
    let mut restarted = false;
    let mut ids = BTreeSet::new();
    for _ in 0..75 {
        cycle(&fleet, &config, Ok(api()), Sample::healthy(now_unix()))
            .await
            .unwrap();
        let (snap, workers) = {
            let engine = fleet.lock().unwrap();
            (engine.snapshot(), engine.workers().to_owned())
        };
        if let Some(error) = snap.last_error {
            eprintln!("{error}");
        }
        for w in &workers {
            ids.insert(w.id.clone());
            eprintln!("{} {:?}, {} free", w.id, w.state, snap.free_slots);
        }
        assert!(ids.len() <= count as usize, "unexpected replacement");
        if workers.is_empty() && !ids.is_empty() {
            assert!(restarted, "workers stopped before simultaneous execution");
            assert_eq!(snap.repositories[0].completed, count as u64);
            assert!(ids.iter().all(|id| !root.join("work").join(id).exists()));
            assert_eq!(snap.free_slots, 0);
            assert!(root
                .join("cache")
                .join(format!(
                    "repo-{}",
                    target.to_ascii_lowercase().replace('/', "@")
                ))
                .join("linux/npm/minirunner-e2e")
                .is_file());
            let mut assigned = BTreeSet::new();
            for run in runs {
                let jobs = read(&format!("repos/{target}/actions/runs/{run}/jobs"));
                assert_eq!(jobs["total_count"], 1);
                let job = &jobs["jobs"][0];
                assert_eq!(job["conclusion"], "success");
                assigned.insert(job["runner_name"].as_str().unwrap().to_owned());
            }
            assert_eq!(assigned, ids);
            assert_eq!(
                read(&format!("repos/{target}/actions/runners"))["total_count"],
                0
            );
            drop(owner);
            std::fs::remove_dir_all(&root).unwrap();
            return;
        }
        if !restarted
            && workers.len() == count as usize
            && workers.iter().all(|w| w.state == WorkerState::Busy)
        {
            assert_eq!(snap.free_slots, 0);
            fleet.lock().unwrap().pause();
            // Reopen persisted state during drain without stopping any container.
            drop(owner);
            fleet = open();
            owner = fleet.lock().unwrap().acquire().unwrap();
            assert_eq!(
                fleet
                    .lock()
                    .unwrap()
                    .workers()
                    .iter()
                    .map(|w| w.id.clone())
                    .collect::<BTreeSet<_>>(),
                ids
            );
            restarted = true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    panic!("live runner timed out");
}
