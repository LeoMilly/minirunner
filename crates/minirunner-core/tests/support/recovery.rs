//! Run a real, network-isolated worker across an abrupt supervisor process exit.
//! Only the registration record is synthetic. No GitHub credentials are used.
use super::*;
use crate::config::{Config, Scope};
use crate::engine::lifecycle::{cycle, Fleet, SupervisorLock};
use crate::github::ReqwestTransport;
use crate::monitor::Sample;
use crate::timeutil::now_unix;
use std::{fs, sync::Mutex, time::Duration};

fn open(root: &Path) -> (Config, Mutex<Fleet>, SupervisorLock) {
    let mut config = Config::default();
    config.github.scope = Scope::Repo;
    config.github.target = "test/private".into();
    config.github.repositories = vec![config.github.target.clone()];
    config.onboarding_completed = true;
    config.cache.root_dir = root.join("cache").display().to_string();
    let mut fleet = Fleet::new(
        config.clone(),
        CommandSpawner::default(),
        OnDemandJit,
        root.join("work"),
    )
    .unwrap();
    let owner = fleet.acquire().unwrap();
    (config, Mutex::new(fleet), owner)
}

async fn offline_cycle(config: &Config, fleet: &Mutex<Fleet>) {
    cycle::<ReqwestTransport>(
        fleet,
        config,
        Err("offline test".into()),
        Sample::healthy(now_unix()),
    )
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires Colima, OrbStack or Docker Desktop and the official runner image"]
async fn docker_recovers_after_supervisor_exit() {
    const CHILD: &str = "MINIRUNNER_RECOVERY_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".MiniRunner smoke, "));
        let (config, fleet, _owner) = open(&root);
        offline_cycle(&config, &fleet).await;
        let mut engine = fleet.lock().unwrap();
        assert_eq!(engine.workers()[0].state, WorkerState::Busy);
        engine.pause();
        engine.publish_snapshot().unwrap();
        // Leave the supervisor lock, mutex and worker live, without unwinding.
        std::process::exit(73);
    }

    let (runtime, temp) = smoke::environment();
    let root = temp.path().canonicalize().unwrap();
    let id = format!("mr-recovery-{}", std::process::id());
    let work = root.join("work").join(&id).join("_work");
    let cache = root.join("cache");
    fs::create_dir_all(&work).unwrap();
    install_hooks(&work).unwrap();
    for (host, _) in cache_mounts(&cache) {
        fs::create_dir_all(host).unwrap();
    }
    let mut args = docker_run_args(&LinuxLaunch {
        worker_id: id.clone(),
        runtime,
        image: DEFAULT_RUNNER_IMAGE.into(),
        memory_gb: 1,
        node_max_old_space_mb: 512,
        platform: "linux/arm64".into(),
        cache_root: cache.clone(),
        work_dir: work.clone(),
        jit_config: String::new(),
        labels: vec![],
    });
    args.truncate(args.len() - 3);
    args.insert(1, "--network=none".into());
    let out = docker_command(&resolve_tool("docker"))
        .args(docker_args(runtime, &[]))
        .args(args)
        .args([
            "sh",
            "-ec",
            r#"
            echo started > _work/in-flight
            GITHUB_JOB=recovery "$ACTIONS_RUNNER_HOOK_JOB_STARTED"
            for i in $(seq 1 300); do
                if test -f _work/continue; then
                    test -s _work/in-flight
                    "$ACTIONS_RUNNER_HOOK_JOB_COMPLETED"
                    echo finished > "$HOME/.npm/recovered"
                    exit 0
                fi
                sleep 0.1
            done
            exit 1
        "#,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let worker = Worker {
        registration: Some(Registration {
            scope: Scope::Repo,
            target: "test/private".into(),
            runner_id: 1,
            organization: false,
        }),
        id,
        os: WorkerOs::Linux,
        state: WorkerState::Pending,
        memory_limit_mb: 1024,
        memory_used_mb: 0,
        work_dir: work.clone(),
        job_name: None,
        started_unix: now_unix(),
        job_started_unix: None,
        handle: String::from_utf8(out.stdout).unwrap().trim().to_string(),
        restart_when_done: false,
        runtime,
    };
    fs::write(
        root.join("work/fleet.json"),
        serde_json::to_vec(&[&worker]).unwrap(),
    )
    .unwrap();
    for _ in 0..100 {
        if hook_status(&worker) == Some(("recovery".into(), false)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(hook_status(&worker), Some(("recovery".into(), false)));
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "runner::recovery::docker_recovers_after_supervisor_exit",
        ])
        .env(CHILD, "1")
        .current_dir(&root)
        .status()
        .unwrap();
    assert_eq!(result.code(), Some(73));
    let (config, fleet, _owner) = open(&root);
    offline_cycle(&config, &fleet).await;
    {
        let engine = fleet.lock().unwrap();
        assert_eq!(engine.workers().len(), 1);
        assert_eq!(engine.workers()[0].handle, worker.handle);
        assert_eq!(engine.workers()[0].state, WorkerState::Draining);
        assert!(engine.snapshot().manual_pause);
    }
    fs::write(work.join("continue"), []).unwrap();
    for _ in 0..100 {
        offline_cycle(&config, &fleet).await;
        if fleet.lock().unwrap().workers().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(fleet.lock().unwrap().workers().is_empty());
    assert_eq!(
        fs::read_to_string(cache.join("npm/recovered"))
            .unwrap()
            .trim(),
        "finished"
    );
    assert!(!work.exists());
    assert_eq!(
        fleet.lock().unwrap().snapshot().repositories[0].completed,
        1
    );
}
