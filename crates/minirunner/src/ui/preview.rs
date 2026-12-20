//! Render the production Rune views with deterministic data and no supervisor.
use super::*;
use minirunner_core::{
    cache::{CacheKind, CacheRecord},
    connect::{assess_environment, EnvironmentProbe, RuntimeStatus, Runtimes},
    runner::{MockSpawner, StaticJit},
    Engine, JobEvent, Sample, TickInput,
};
pub(super) fn demo() -> Ui {
    let mut ui = init_placeholder();
    let mut config = Config::default();
    config.github.target = "acme/private-web".into();
    config.github.scope = Scope::Repo;
    config.github.auth_mode = minirunner_core::config::AuthMode::Pat;
    ui.target = TextEdit::new(config.github.target.clone());
    let root = std::env::temp_dir().join(format!("minirunner-preview-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut engine = Engine::new(
        config,
        MockSpawner::default(),
        StaticJit("preview".into()),
        root.clone(),
    )
    .unwrap();
    engine.tick(TickInput {
        now: 1,
        sample: Sample::healthy(1),
        events: vec![],
    });
    let mut sample = Sample::healthy(2);
    sample.cpu_percent = 26.;
    sample.mem_used_percent = 44.;
    engine.tick(TickInput {
        now: 2,
        sample,
        events: vec![JobEvent::Start {
            worker_id: "w1".into(),
            job_name: "next-build".into(),
        }],
    });
    engine.replace_cache_records(
        [
            (CacheKind::Cargo, 1620),
            (CacheKind::Npm, 812),
            (CacheKind::Pnpm, 476),
        ]
        .into_iter()
        .map(|(kind, mb)| CacheRecord {
            kind,
            path: root.join(kind.as_str()),
            size_bytes: mb * 1048576,
            locked: true,
            last_access_unix: 1,
        })
        .collect(),
    );
    let mut snap = engine.snapshot();
    let choices: Vec<String> = vec![
        "acme/private-web".into(),
        "acme/api".into(),
        "acme/docs".into(),
    ];
    let selected = &choices[..2];
    snap.config.github.repositories = selected.to_vec();
    ui.target = TextEdit::new(selected.join(", "));
    ui.app_mode = true;
    snap.repositories = selected
        .iter()
        .enumerate()
        .map(|(i, name)| minirunner_core::engine::pool::RepoView {
            name: name.clone(),
            queued: 0,
            running: usize::from(i == 0),
            completed: [24, 12][i],
            minutes: [121, 45][i],
            weight: 1,
        })
        .collect();
    snap.workers.truncate(1);
    snap.workers[0].repository = selected[0].clone();
    snap.idle_slots = 0;
    snap.config.router.enabled = true;
    snap.config.router.github_max_concurrent = Some(1);
    snap.config.router.blacksmith_max_concurrent = Some(1);
    snap.local_queued = Some(0);
    snap.queue_sampled_at = Some(snap.now_unix);
    snap.hosted_jobs = Some(minirunner_core::github::HostedJobs {
        github: minirunner_core::github::JobCounts {
            running: 1,
            queued: 0,
        },
        blacksmith: Default::default(),
    });
    snap.reservations = Some(minirunner_core::engine::Reservations {
        local: 1,
        github: 1,
        external: 0,
    });
    snap.billing_used_minutes = Some(132.);
    snap.billing_net_amount = Some(0.);
    ui.policy = snap.config.router.clone();
    ui.routing = routing::Fields::new(&ui.policy);
    ui.snapshot = Some(snap);
    std::fs::remove_dir_all(root).unwrap();
    ui.environment = Some(example_report());
    ui.helper = HelperStatus::Available;
    ui.wizard = false;
    ui
}

pub(super) fn example_report() -> EnvironmentReport {
    assess_environment(&EnvironmentProbe {
        os_name: "macos".into(),
        os_version: "15.2".into(),
        ram_gb: 16.,
        available_ram_gb: 13.,
        disk_free_gb: 80.,
        disk_total_gb: 256.,
        runtimes: Runtimes {
            docker_cli: true,
            desktop: RuntimeStatus {
                installed: true,
                running: false,
                reachable: false,
            },
            colima: RuntimeStatus {
                installed: true,
                running: true,
                reachable: true,
            },
        },
    })
}

pub fn capture() {
    rune::run(rune::AppSpec::<Ui> {
        scenes: &[
            ("overview", |_| {}),
            ("setup", |u| u.wizard = true),
            ("github", |u| {
                u.wizard = true;
                u.step = 2
            }),
            ("limits", |u| {
                u.wizard = true;
                u.step = 3
            }),
            ("repositories", |u| u.tab = Tab::Projects),
            ("workers", |u| u.tab = Tab::Workers),
            ("cache", |u| u.tab = Tab::Cache),
            ("priority", |u| {
                u.tab = Tab::Priority;
                u.policy.enabled = true
            }),
            ("priority-all", |u| {
                u.tab = Tab::Priority;
                u.policy.blacksmith_enabled = true;
                u.policy.publish_state = true;
                u.korean = false;
            }),
            ("router", |u| u.tab = Tab::Router),
        ],
        ..rune::AppSpec::new("MiniRunner", (980., 620.), demo, view)
    });
}
