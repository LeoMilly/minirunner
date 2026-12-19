//! Render the production Rune views with deterministic data and no supervisor.
use super::*;
use minirunner_core::{
    cache::{CacheKind, CacheRecord},
    connect::{assess_environment, EnvironmentProbe},
    runner::{MockSpawner, StaticJit},
    Engine, JobEvent, Sample, TickInput,
};
fn demo() -> Ui {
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
    ui.snapshot = Some(engine.snapshot());
    std::fs::remove_dir_all(root).unwrap();
    ui.environment = Some(assess_environment(&EnvironmentProbe {
        os_name: "macos".into(),
        os_version: "15.2".into(),
        ram_gb: 16.,
        available_ram_gb: 13.,
        disk_free_gb: 80.,
        disk_total_gb: 256.,
        docker_installed: true,
        docker_running: false,
        docker_detail: "Docker Desktop is not running".into(),
        colima_installed: true,
        colima_running: true,
        colima_detail: "Colima is running".into(),
    }));
    ui.wizard = false;
    ui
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
            ("workers", |u| u.tab = Tab::Workers),
            ("cache", |u| u.tab = Tab::Cache),
            ("router", |u| u.tab = Tab::Router),
        ],
        ..rune::AppSpec::new("MiniRunner", (980., 620.), demo, view)
    });
}
