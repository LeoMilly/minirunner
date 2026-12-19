//! Opt-in integration test for a dedicated private repository with smoke.yml.
//! Only run this against a repository whose workflows and writers you trust.
use minirunner_core::{
    config::{Config, LinuxRuntime, ProviderKind, Scope},
    engine::lifecycle::{cycle, Fleet},
    github::{GithubApi, GithubClient, GithubEndpoint, ReqwestTransport},
    monitor::Sample,
    runner::{CommandSpawner, OnDemandJit, WorkerState},
    timeutil::now_unix,
};
use std::{process::Command, sync::Mutex, time::Duration};

#[tokio::test]
#[ignore = "requires a private smoke repository, GitHub CLI and Docker Desktop"]
async fn live_ephemeral_runner() {
    let target = std::env::var("MINIRUNNER_TEST_REPO").expect("MINIRUNNER_TEST_REPO");
    let auth = Command::new("gh").args(["auth", "token"]).output().unwrap();
    assert!(auth.status.success());
    let token = String::from_utf8(auth.stdout).unwrap();
    let api = || {
        GithubClient::new(
            ReqwestTransport::new(token.trim()).unwrap(),
            GithubEndpoint::new(Scope::Repo, &target),
            2000.,
        )
    };
    let root = tempfile::tempdir().unwrap().keep().canonicalize().unwrap();
    eprintln!("test root {}", root.display());
    let mut config = Config::default();
    config.github.scope = Scope::Repo;
    config.github.target = target.clone();
    config.runners.linux_runtime = LinuxRuntime::Docker;
    config.runners.container_memory_gb = 2;
    config.runners.node_max_old_space_mb = 1024;
    config.runners.max_concurrent = 1;
    config.runners.max_idle = 1;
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
    let mut dispatched = false;
    let mut drained = false;
    let mut work = None;
    for _ in 0..75 {
        cycle(&fleet, &config, Ok(api()), Sample::healthy(now_unix()))
            .await
            .unwrap();
        {
            let (snap, worker) = {
                let engine = fleet.lock().unwrap();
                (engine.snapshot(), engine.workers().first().cloned())
            };
            if let Some(error) = snap.last_error {
                eprintln!("{error}");
            }
            let Some(worker) = worker else {
                assert!(drained, "runner stopped before drain");
                assert!(!work
                    .as_ref()
                    .is_some_and(|p: &std::path::PathBuf| p.exists()));
                assert!(snap.free_slots == 0);
                assert!(root
                    .join("cache")
                    .join(format!(
                        "repo-{}",
                        target.to_ascii_lowercase().replace('/', "@")
                    ))
                    .join("linux/npm/minirunner-e2e")
                    .is_file());
                assert!(!api().list_recent_jobs().await.unwrap().is_empty());
                drop(owner);
                std::fs::remove_dir_all(&root).unwrap();
                return;
            };
            if let Some(previous) = &work {
                assert_eq!(previous, &worker.work_dir, "unexpected replacement");
            }
            work = Some(worker.work_dir.clone());
            eprintln!("{} {:?}, {} free", worker.id, worker.state, snap.free_slots);
            if worker.state == WorkerState::Idle && !dispatched {
                assert_eq!(snap.free_slots, 1);
                api()
                    .upsert_variable("MINIRUNNER_STATE", &snap.state_json)
                    .await
                    .unwrap();
                assert!(Command::new("gh")
                    .args(["workflow", "run", "smoke.yml", "--repo", &target])
                    .status()
                    .unwrap()
                    .success());
                dispatched = true;
            }
            if worker.state == WorkerState::Busy && !drained {
                assert_eq!(snap.free_slots, 0);
                fleet.lock().unwrap().pause();
                api()
                    .upsert_variable("MINIRUNNER_STATE", &snap.state_json)
                    .await
                    .unwrap();
                // Simulate a supervisor restart while the real job is still running.
                drop(owner);
                fleet = open();
                owner = fleet.lock().unwrap().acquire().unwrap();
                assert_eq!(fleet.lock().unwrap().workers()[0].id, worker.id);
                drained = true;
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    panic!("live runner timed out");
}
