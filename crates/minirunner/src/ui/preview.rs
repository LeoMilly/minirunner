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
    ui.korean = std::env::var("MINIRUNNER_SNAPSHOT_LANG").as_deref() == Ok("ko");
    #[cfg(debug_assertions)]
    {
        ui.preview_dark =
            Some(std::env::var("MINIRUNNER_SNAPSHOT_THEME").as_deref() != Ok("light"));
    }
    let mut config = Config::default();
    config.github.target = "acme/private-web".into();
    config.github.scope = Scope::Repo;
    config.github.auth_mode = minirunner_core::config::AuthMode::Pat;
    ui.target = TextEdit::new(config.github.target.clone());
    let root = std::env::temp_dir().join(format!(
        "minirunner-preview-{}",
        minirunner_core::manifest::generate_state().unwrap()
    ));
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
            sampled_at: Some(470),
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
    snap.workers[0].elapsed_sec = 138;
    snap.now_unix = 480;
    snap.config.onboarding_completed = true;
    snap.history = (0..48)
        .map(|i| {
            let phase = i as f32;
            minirunner_core::engine::HistoryPoint {
                at_unix: i * 10 + 10,
                cpu_percent: if i == 47 {
                    26.
                } else {
                    30. + (phase * 0.8).sin() * 8.
                        + (phase * 1.8).cos() * 6.
                        + (phase * 2.8).sin() * 6.
                        + if (15..27).contains(&i) { 23. } else { 0. }
                },
                mem_used_percent: if i == 47 {
                    44.
                } else {
                    34. + phase * 0.22 + (phase * 0.45).cos() * 4. + (phase * 1.6).sin() * 2.
                },
                disk_free_gb: if i < 22 { 84. } else { 80. },
            }
        })
        .collect();
    ui.supervisor_running = true;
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
                vm_memory_bytes: None,
            },
            orbstack: RuntimeStatus::default(),
            colima: RuntimeStatus {
                installed: true,
                running: true,
                reachable: true,
                vm_memory_bytes: Some(12 * 1_073_741_824),
            },
        },
    })
}

fn auto(u: &mut Ui) {
    let snap = u.snapshot.as_mut().unwrap();
    snap.config.router.enabled = false;
    snap.config.router.github_auto = true;
    u.policy = snap.config.router.clone();
    snap.sync_history = vec![minirunner_core::router::SyncRecord {
        at_unix: snap.now_unix - 8,
        ok: true,
        free_slots: 1,
        detail: "Updated".into(),
        reason: "heartbeat".into(),
        overflow_label: "ubuntu-latest".into(),
        payload_json: String::new(),
    }];
}
fn pool(u: &mut Ui) {
    use minirunner_core::free_pool::{Check, Decision, GITHUB};
    auto(u);
    let snap = u.snapshot.as_mut().unwrap();
    snap.config.router.github_auto = false;
    snap.config.router.free_pool = Some(minirunner_core::config::FreePool::for_owner(true));
    snap.config.github.app_organization = Some(true);
    snap.config.github.auth_mode = minirunner_core::config::AuthMode::GithubApp;
    snap.config.github.app_billing = true;
    snap.free_slots = 0;
    snap.active_slots = 2;
    snap.max_concurrent = 2;
    snap.hosted_jobs = Some(Default::default());
    snap.free_pool = Some(Decision {
        checked_at: snap.now_unix - 22,
        github: Check::Ready,
        blacksmith: Check::Ready,
        label: GITHUB.into(),
    });
    let sync = &mut snap.sync_history[0];
    sync.free_slots = 0;
    sync.overflow_label = GITHUB.into();
    u.policy = snap.config.router.clone();
    u.tab = Tab::Priority;
}

fn first_run(u: &mut Ui, step: u8) {
    let snap = u.snapshot.as_mut().unwrap();
    snap.config.onboarding_completed = false;
    snap.config.router.enabled = false;
    snap.workers.clear();
    u.wizard = true;
    u.step = step;
}

fn mode_choice(u: &mut Ui, review: bool) {
    let c = Config::default();
    first_run(u, if review { 3 } else { 2 });
    u.snapshot.as_mut().unwrap().config = c.clone();
    load_wizard(u, &c);
    prerequisites::suggest_limits(u);
    let repo = minirunner_core::fixed::Repository {
        id: 42,
        name: "acme/private-web".into(),
        default_branch: "main".into(),
    };
    u.mode.target = TextEdit::new(repo.name.clone());
    if review {
        u.mode.review = Some((
            c,
            minirunner_core::fixed::Review {
                repositories: vec![repo],
                group: None,
            },
        ));
    }
}

fn shared_fixed(u: &mut Ui, org: bool, review: bool) {
    use minirunner_core::fixed::{Group, Repository, Review};
    mode_choice(u, review);
    let checked = Review {
        repositories: ["acme/web", "acme/api", "acme/mobile"]
            .iter()
            .enumerate()
            .map(|(i, n)| Repository {
                id: 42 + i as u64,
                name: (*n).into(),
                default_branch: "main".into(),
            })
            .collect(),
        group: org.then(|| Group {
            id: 17,
            name: "MiniRunner".into(),
            owner: "acme".into(),
            organization_id: 83,
        }),
    };
    u.mode.use_review(&checked);
    if let Some((_, repo)) = &mut u.mode.review {
        *repo = checked;
    }
}

fn fixed_active(u: &mut Ui) {
    let registrations = minirunner_core::fixed::Registrations {
        sharing: None,
        repository_id: 42,
        slots: (1..=2)
            .map(|n| minirunner_core::fixed::Identity {
                key: format!("{n:032x}"),
                runner_id: n,
            })
            .collect(),
    };
    let config = minirunner_core::fixed::configuration(
        &Config::default(),
        "acme/private-web",
        registrations,
        LinuxRuntime::Colima,
        3,
    )
    .unwrap();
    let snap = u.snapshot.as_mut().unwrap();
    snap.config = config.clone();
    snap.free_pool = None;
    snap.sync_history.clear();
    snap.workers.clear();
    snap.repositories.clear();
    snap.manual_pause = true;
    snap.paused = true;
    snap.active_slots = 0;
    snap.idle_slots = 0;
    snap.free_slots = 0;
    load_wizard(u, &config);
    u.wizard = false;
    u.tab = Tab::Priority;
}

fn shared_projects(u: &mut Ui, organization: bool) {
    use minirunner_core::fixed::{Additional, Group, Identity, RepositoryRef, Sharing};
    let mut worker = u.snapshot.as_ref().unwrap().workers[0].clone();
    fixed_active(u);
    let snap = u.snapshot.as_mut().unwrap();
    let mut cfg = snap.config.clone();
    let g = &mut cfg.github;
    let fixed = g.fixed.as_mut().unwrap();
    let repos = ["acme/web", "acme/api", "acme/mobile"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| RepositoryRef {
            name: name.into(),
            id: 42 + i as u64,
        })
        .collect::<Vec<_>>();
    worker.repository = repos[0].name.clone();
    worker.status = "busy".into();
    worker.id = fixed.slots[0].name();
    snap.workers.push(worker.clone());
    worker.id = fixed.slots[1].name();
    worker.repository = if organization {
        "acme".into()
    } else {
        repos[1].name.clone()
    };
    worker.status = "idle".into();
    worker.job_name = None;
    snap.workers.push(worker);
    snap.active_slots = 1;
    snap.idle_slots = 1;
    snap.manual_pause = false;
    snap.paused = false;
    fixed.sharing = Some(if organization {
        g.scope = Scope::Org;
        g.target = "acme".into();
        fixed.repository_id = 83;
        Sharing::Organization {
            group: Group {
                owner: "acme".into(),
                organization_id: 83,
                id: 17,
                name: "MiniRunner".into(),
            },
            repositories: repos,
        }
    } else {
        snap.repositories = repos
            .iter()
            .enumerate()
            .map(|(index, r)| minirunner_core::engine::pool::RepoView {
                name: r.name.clone(),
                sampled_at: Some(478),
                queued: usize::from(index == 2),
                running: usize::from(index == 0),
                ..Default::default()
            })
            .collect();
        g.target = repos[0].name.clone();
        Sharing::Repositories {
            others: repos
                .into_iter()
                .skip(1)
                .map(|repository| {
                    let slots = (1..=2)
                        .map(|runner_id| Identity {
                            key: format!("{:032x}", repository.id * 10 + runner_id),
                            runner_id,
                        })
                        .collect();
                    Additional { repository, slots }
                })
                .collect(),
        }
    });
    cfg.validate().unwrap();
    snap.config = cfg.clone();
    load_wizard(u, &cfg);
    u.tab = Tab::Projects;
}

fn public(u: &mut Ui, screen: &str) {
    first_run(u, 2);
    u.github.pool = true;
    u.github.quick.demo_public(screen);
}

fn saved(u: &mut Ui) {
    auto(u);
    let snap = u.snapshot.as_mut().unwrap();
    snap.config.github.auth_mode = minirunner_core::config::AuthMode::GithubApp;
    snap.config.github.app_id = "1234".into();
    snap.config.github.installation_id = "5678".into();
    snap.config.github.app_organization = Some(true);
    snap.workers.clear();
    open_setup(u, Some(true));
}

pub fn capture() {
    rune::run(rune::AppSpec::<Ui> {
        scenes: &[
            ("pool", pool),
            ("pool-ci", |u| {
                pool(u);
                workflow::select(u, 0);
                workflow::switch(u, true);
            }),
            ("github-public", |u| public(u, "welcome")),
            ("github-publisher", |u| public(u, "publisher")),
            ("github-link", |u| public(u, "link")),
            ("github-accounts", |u| public(u, "accounts")),
            ("github-install", |u| public(u, "install")),
            ("github-select", |u| public(u, "repos")),
            ("github-shared", |u| {
                first_run(u, 2);
                u.github.pool = true;
                u.github.quick.demo_shared(false);
            }),
            ("github-device", |u| {
                first_run(u, 2);
                u.busy = true;
                u.github.pool = true;
                u.github.quick.demo_shared(true);
            }),
            ("github-private-install", |u| {
                first_run(u, 2);
                u.busy = true;
                u.github.quick.demo_installation();
            }),
            ("github-pool", |u| {
                first_run(u, 2);
                u.github.pool = true;
                u.github.quick.demo_organization();
            }),
            ("overview", auto),
            ("overview-hybrid", |_| {}),
            ("overview-retry", |u| {
                let snap = u.snapshot.as_mut().unwrap();
                snap.docker_unavailable = true;
                snap.free_slots = 0;
                snap.config.runners.linux_runtime = LinuxRuntime::OrbStack;
            }),
            ("overview-empty", |u| {
                auto(u);
                let snap = u.snapshot.as_mut().unwrap();
                snap.workers.clear();
                snap.active_slots = 0;
                snap.free_slots = 2;
                snap.sync_history.last_mut().unwrap().free_slots = 2;
            }),
            ("router-auto", |u| {
                auto(u);
                u.tab = Tab::Router;
            }),
            ("router-existing", |u| {
                auto(u);
                u.tab = Tab::Router;
                workflow::switch(u, true);
            }),
            ("priority-auto", |u| {
                auto(u);
                u.tab = Tab::Priority;
            }),
            ("setup", |u| first_run(u, 1)),
            ("setup-orbstack", |u| {
                first_run(u, 1);
                let r = &mut u.environment.as_mut().unwrap().runtimes;
                r.orbstack = r.colima;
                r.colima = r.desktop;
                u.runtime = LinuxRuntime::OrbStack;
            }),
            ("orbstack-missing", |u| {
                first_run(u, 1);
                u.runtime = LinuxRuntime::OrbStack;
                u.install.tools.brew = true;
            }),
            ("orbstack-retry", |u| {
                first_run(u, 1);
                u.runtime = LinuxRuntime::OrbStack;
                let r = &mut u.environment.as_mut().unwrap().runtimes;
                r.orbstack = r.desktop;
                r.orbstack.running = true;
            }),
            ("missing", |u| {
                first_run(u, 1);
                let r = &mut u.environment.as_mut().unwrap().runtimes;
                r.colima = RuntimeStatus {
                    installed: false,
                    running: false,
                    reachable: false,
                    vm_memory_bytes: None,
                };
                r.docker_cli = false;
                r.desktop = r.colima;
                u.install.tools.brew = true;
            }),
            ("github", |u| first_run(u, 2)),
            ("github-fixed", |u| mode_choice(u, false)),
            ("fixed-review", |u| {
                mode_choice(u, true);
                u.mode.count = 4;
                prerequisites::suggest_limits(u);
            }),
            ("fixed-active", fixed_active),
            ("fixed-projects", |u| shared_projects(u, false)),
            ("fixed-org-projects", |u| shared_projects(u, true)),
            ("fixed-shared-settings", |u| {
                shared_projects(u, false);
                u.tab = Tab::Priority;
            }),
            ("fixed-repos", |u| shared_fixed(u, false, false)),
            ("fixed-org", |u| shared_fixed(u, true, false)),
            ("fixed-repos-review", |u| shared_fixed(u, false, true)),
            ("fixed-org-review", |u| shared_fixed(u, true, true)),
            ("github-auto", |u| {
                first_run(u, 2);
                u.github.automatic = true;
            }),
            ("saved", saved),
            ("advanced", |u| {
                saved(u);
                u.github.show_advanced();
            }),
            ("limits", |u| {
                first_run(u, 3);
                u.adjust_limits = true;
                u.app_mode = false;
            }),
            ("repositories", |u| u.tab = Tab::Projects),
            ("workers", |u| u.tab = Tab::Workers),
            ("cache-settings", |u| {
                u.tab = Tab::Cache;
                let cache = &mut u.snapshot.as_mut().unwrap().config.cache;
                cache.cleanup_projects = vec!["~/dev/app".into()];
                cache.cleanup_ci = vec!["web-ci".into()];
                cache.cleanup_xcode = true;
                cache.cleanup_runners = vec!["~/actions-runner".into()];
                cache::open_settings(u);
            }),
            ("cache", |u| {
                u.tab = Tab::Cache;
                let snapshot = u.snapshot.as_mut().unwrap();
                snapshot.config.cache.cleanup_projects = vec!["~/dev/app".into()];
                snapshot.config.cache.cleanup_ci = vec!["web-ci".into()];
                snapshot.config.cache.cleanup_xcode = true;
                snapshot.config.cache.cleanup_runners = vec!["~/actions-runner".into()];
                u.cache.last = Some(minirunner_host::cleanup::LastCleanup {
                    at_unix: 1,
                    count: 3,
                    recovered_bytes: 4_241_000_000,
                });
            }),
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
            ("router", |u| {
                u.snapshot.as_mut().unwrap().config.router.enabled = false;
                u.tab = Tab::Router;
            }),
        ],
        ..rune::AppSpec::new("MiniRunner", (980., 620.), demo, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn render(ui: Ui) -> Runtime<Ui> {
        let mut rt = Runtime::new(ui, view, (840., 520.), Env::new(true, 1.));
        rt.frame(0.);
        rt
    }

    fn click(rt: &mut Runtime<Ui>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            (0.0..840.).contains(&x) && (0.0..520.).contains(&y),
            "{key} is offscreen ({x}, {y})"
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
    }

    #[test]
    fn cleanup_settings_allow_cancel_without_changing_enrolled_folders() {
        for korean in [true, false] {
            let mut ui = demo();
            ui.korean = korean;
            ui.tab = Tab::Cache;
            ui.snapshot.as_mut().unwrap().config.cache.cleanup_ci = vec!["web-ci".into()];
            let mut rt = render(ui);
            assert!(rt.find("cache-toggle").is_some());
            click(&mut rt, "cache-edit");
            assert!(rt.find("cache-threshold-input").is_some());
            click(&mut rt, "cache-xcode");
            click(&mut rt, "remove-web-ci");
            assert!(rt.find("remove-web-ci").is_none());
            click(&mut rt, "cache-cancel");
            assert!(
                !rt.state
                    .snapshot
                    .as_ref()
                    .unwrap()
                    .config
                    .cache
                    .cleanup_xcode
            );
            click(&mut rt, "cache-edit");
            assert!(rt.find("remove-web-ci").is_some());
        }
    }

    #[test]
    fn first_launch_can_choose_fixed_or_auto_without_registering_either() {
        for korean in [true, false] {
            let mut ui = demo();
            ui.korean = korean;
            mode_choice(&mut ui, false);
            let mut rt = render(ui);
            assert!(rt.state.mode.fixed && rt.find("connect-github").is_none());
            assert!(rt.find("fixed-repo-input").is_some());
            assert!(rt.find("finish").is_none());
            click(&mut rt, "mode-auto");
            assert!(!rt.state.mode.fixed && rt.state.github.pool);
            assert!(rt.find("connect-github").is_some() && rt.find("check-fixed").is_none());
            click(&mut rt, "mode-fixed");
            assert_eq!(rt.state.mode.target.text, "acme/private-web");
            rt.state.mode.target = TextEdit::new("https://example.org/public");
            rt.frame(0.);
            click(&mut rt, "check-fixed");
            assert!(rt.find("setup-message").is_some() && !rt.state.busy);
            assert!(rt.state.mode.review.is_none());
            assert_eq!(rt.state.step, 2);
        }
    }

    #[test]
    fn fixed_picker_accepts_all_counts_and_preserves_manual_memory_and_auto_draft() {
        for korean in [true, false] {
            let mut ui = demo();
            ui.korean = korean;
            mode_choice(&mut ui, true);
            let mut rt = render(ui);
            assert_eq!(rt.state.mode.count, 2);
            assert_eq!(rt.state.memory.text, "5");
            let automatic_count = rt.state.slots.text.clone();
            for n in 1..=minirunner_core::config::MAX_RUNNERS {
                click(&mut rt, &format!("fixed-count-{n}"));
                assert_eq!(rt.state.mode.count, n);
                assert!(modes::confirm_label(&rt.state).contains(&n.to_string()));
                assert!(modes::ready(&rt.state));
                assert_eq!(rt.state.memory.text, (11 / n).min(6).to_string());
                assert_eq!(rt.state.slots.text, automatic_count);
            }
            assert!(rt.find("fixed-count-0").is_none() && rt.find("fixed-count-9").is_none());
            rt.state.memory = TextEdit::new("3");
            rt.state.limits_edited = true;
            click(&mut rt, "fixed-count-1");
            assert_eq!(rt.state.memory.text, "3");
            assert_eq!(
                modes::confirm_label(&rt.state),
                if korean {
                    "러너 1개로 시작"
                } else {
                    "Start 1 runner"
                }
            );
            click(&mut rt, "back");
            click(&mut rt, "mode-auto");
            assert!(rt.find("fixed-count").is_none());
            click(&mut rt, "mode-fixed");
            assert_eq!(rt.state.mode.count, 1);
        }
    }

    #[test]
    fn resize_requires_pause_and_drain_and_cancel_restores_the_saved_count() {
        let mut ui = demo();
        let live = ui.snapshot.as_ref().unwrap().workers[0].clone();
        fixed_active(&mut ui);
        ui.snapshot.as_mut().unwrap().manual_pause = false;
        let mut rt = render(ui);
        assert!(rt.find("change-count").is_none());
        let snap = rt.state.snapshot.as_mut().unwrap();
        snap.manual_pause = true;
        snap.workers.push(live);
        let mut rt = render(rt.state);
        assert!(rt.find("change-count").is_none());
        rt.state.snapshot.as_mut().unwrap().workers.clear();
        let mut rt = render(rt.state);
        click(&mut rt, "change-count");
        assert_eq!(rt.state.mode.target.text, "acme/private-web");
        assert_eq!(rt.state.mode.count, 2);
        // No host handle in a preview. Supply the result of the repository check.
        let config = rt.state.snapshot.as_ref().unwrap().config.clone();
        let repo = minirunner_core::fixed::Repository {
            id: 42,
            name: config.github.target.clone(),
            default_branch: "main".into(),
        };
        rt.state.mode.review = Some((
            config.clone(),
            minirunner_core::fixed::Review {
                repositories: vec![repo],
                group: None,
            },
        ));
        rt.state.step = 3;
        rt.state.korean = true;
        let mut rt = render(rt.state);
        click(&mut rt, "fixed-count-1");
        assert_eq!(modes::confirm_label(&rt.state), "러너 1개 설정 저장");
        assert!(rt.find("fixed-offline-note").is_some());
        assert!(rt.find("fixed-memory-warning").is_none());
        assert_eq!(rt.state.memory.text, "3");
        click(&mut rt, "fixed-count-8");
        assert_eq!(rt.state.mode.count, 8);
        assert_eq!(rt.state.memory.text, "3");
        assert!(rt.find("fixed-offline-note").is_none());
        assert!(rt.find("fixed-memory-warning").is_some());
        rt.state.snapshot.as_mut().unwrap().manual_pause = false;
        assert!(!modes::ready(&rt.state));
        rt.state.snapshot.as_mut().unwrap().manual_pause = true;
        click(&mut rt, "cancel-setup");
        assert_eq!(rt.state.mode.count, 2);
        assert_eq!(rt.state.snapshot.unwrap().config, config);
    }

    #[test]
    fn shared_projects_offer_each_selected_workflow_without_a_router() {
        for org in [true, false] {
            let mut ui = demo();
            shared_projects(&mut ui, org);
            let mut rt = render(ui);
            click(&mut rt, "setup-2");
            assert_eq!(workflow::selected(&rt.state), Some("acme/mobile"));
            assert!(rt.find("repo-next").is_some());
            click(&mut rt, "repo-next");
            assert_eq!(workflow::selected(&rt.state), Some("acme/web"));
            assert_eq!(
                rt.state.snapshot.as_ref().unwrap().config.route_yaml(),
                "runs-on: self-hosted"
            );
        }
    }

    #[test]
    fn both_sharing_forms_keep_separate_inputs_and_invalidate_old_approvals() {
        for korean in [true, false] {
            let mut ui = demo();
            ui.korean = korean;
            shared_fixed(&mut ui, false, false);
            let mut rt = render(ui);
            click(&mut rt, "fixed-organization");
            assert!(
                rt.find("fixed-group-input").is_some() && rt.find("fixed-repo-input").is_none()
            );
            assert_eq!(rt.state.mode.owner.text, "acme");
            click(&mut rt, "fixed-repositories");
            assert_eq!(rt.state.mode.target.text, "acme/web, acme/api, acme/mobile");
            for org in [false, true] {
                let mut ui = demo();
                ui.korean = korean;
                shared_fixed(&mut ui, org, true);
                let mut rt = render(ui);
                assert!(modes::ready(&rt.state));
                assert!(rt.find("fixed-sharing-summary").is_some());
                click(&mut rt, "fixed-count-3");
                let review = &rt.state.mode.review.as_ref().unwrap().1;
                assert_eq!(
                    review.registrations(rt.state.mode.count),
                    if org { 3 } else { 9 }
                );
                click(&mut rt, "back");
                click(
                    &mut rt,
                    if org {
                        "fixed-repositories"
                    } else {
                        "fixed-organization"
                    },
                );
                assert!(rt.state.mode.review.is_none());
            }
        }
    }

    #[test]
    fn fixed_review_is_bound_to_the_reviewed_repository_and_can_be_canceled() {
        let mut ui = demo();
        mode_choice(&mut ui, true);
        let mut rt = render(ui);
        assert!(rt.find("finish").is_some() && rt.find("slots-input").is_none());
        assert!(rt.find("memory-input").is_some());
        rt.state
            .snapshot
            .as_mut()
            .unwrap()
            .config
            .runners
            .max_concurrent = 7;
        assert!(!modes::ready(&rt.state));
        let mut rt = render(rt.state);
        assert!(rt.find("finish").is_none());
        click(&mut rt, "back");
        click(&mut rt, "mode-auto");
        assert!(rt.state.mode.review.is_none());
        let mut ui = demo();
        fixed_active(&mut ui);
        let mut rt = render(ui);
        click(&mut rt, "change-mode");
        assert!(rt.state.mode.fixed);
        click(&mut rt, "mode-auto");
        assert!(rt.find("connect-github").is_some());
        click(&mut rt, "cancel-setup");
        assert!(!rt.state.wizard && rt.state.mode.fixed);
        assert!(rt.state.snapshot.as_ref().unwrap().config.is_fixed());
    }

    #[test]
    fn existing_dynamic_connection_is_preserved_when_opening_the_mode_picker() {
        let mut ui = demo();
        saved(&mut ui);
        let mut rt = render(ui);
        assert!(!rt.state.mode.fixed);
        click(&mut rt, "mode-fixed");
        assert!(rt.find("fixed-repo-input").is_some());
        assert!(rt.find("reconnect").is_none());
        click(&mut rt, "mode-auto");
        assert!(rt.find("reconnect").is_some());
        click(&mut rt, "cancel-setup");
        assert!(!rt.state.wizard && !rt.state.mode.fixed);
        assert_eq!(
            rt.state.snapshot.as_ref().unwrap().config.github.app_id,
            "1234"
        );
    }

    #[test]
    fn github_auto_and_owner_controls_work_in_a_small_window() {
        let mut ui = demo();
        first_run(&mut ui, 2);
        // Exercise the real initial state with and without a distributor preset.
        assert!(!ui.github.quick.shared);
        assert!(!ui.github.pool && !ui.github.automatic);
        ui.environment
            .as_mut()
            .unwrap()
            .runtimes
            .colima
            .vm_memory_bytes = Some(8_308_367_360);
        let mut rt = render(ui);
        click(&mut rt, "auto-github");
        assert!(rt.state.github.automatic);
        assert_eq!(rt.state.slots.text, "1");
        click(&mut rt, "free-pool");
        assert!(rt.state.github.pool && !rt.state.github.automatic);
        assert_eq!(rt.state.slots.text, "2");
        assert_eq!(rt.state.memory.text, "3");
        click(&mut rt, "organization");
        assert!(rt.find("organization-login").is_some());
        click(&mut rt, "personal");
        assert!(rt.find("organization-login").is_none());
        click(&mut rt, "only-mac");
        assert!(!rt.state.github.automatic && !rt.state.github.pool);
        assert!(rt.find("connect-github").is_some());
        assert!(rt.find("finish").is_none());
    }

    #[test]
    fn public_setup_separates_publisher_actions_from_sign_in() {
        let mut ui = demo();
        first_run(&mut ui, 2);
        let mut rt = render(ui);
        for key in [
            "shared-app",
            "public-app",
            "public-login",
            "register-public",
            "login-device",
        ] {
            assert!(rt.find(key).is_none(), "unexpected {key}");
        }
        click(&mut rt, "other-options");
        assert!(rt.find("connect-github").is_none());
        click(&mut rt, "public-app");
        if rt.find("public-link").is_none() {
            assert!(rt.find("register-public").is_none());
            let mut ui = demo();
            public(&mut ui, "link");
            rt = render(ui);
        }
        assert!(rt.find("public-link").is_some());
        assert!(rt.find("register-public").is_some());
        assert!(rt.find("organization-login").is_none());
        assert!(rt.find("connect-github").is_none());
        assert!(rt.find("public-login").is_some());
        click(&mut rt, "register-public");
        for key in [
            "publisher-owner",
            "open-registration",
            "publisher-link",
            "check-public",
            "publisher-back",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        assert!(rt.find("public-login").is_none());
        click(&mut rt, "publisher-back");
        click(&mut rt, "leave-public");
        assert!(rt.find("public-link").is_none());
        assert!(rt.find("connect-github").is_some());

        let mut ui = demo();
        public(&mut ui, "welcome");
        let rt = render(ui);
        assert!(rt.find("public-login").is_some());
        for key in [
            "register-public",
            "public-link",
            "organization-login",
            "connect-github",
            "github-app-link",
            "finish",
        ] {
            assert!(rt.find(key).is_none(), "{key}");
        }
        let mut ui = demo();
        public(&mut ui, "install");
        let mut rt = render(ui);
        assert!(rt.find("public-install").is_some());
        assert!(rt.find("public-retry").is_some());
        click(&mut rt, "public-reset");
        assert!(rt.find("public-login").is_some());
        assert!(rt.find("public-retry").is_none());
    }

    #[test]
    fn public_picker_requires_selection_and_clears_it_when_changing_accounts() {
        let mut ui = demo();
        public(&mut ui, "repos");
        let mut rt = render(ui);
        assert!(rt.find("public-confirm").is_some());
        click(&mut rt, "public-repo-0");
        click(&mut rt, "public-repo-3");
        assert!(rt.find("public-confirm").is_none());
        click(&mut rt, "public-repo-1");
        assert!(rt.find("public-confirm").is_some());
        click(&mut rt, "public-accounts");
        assert!(rt.find("public-confirm").is_none());
        assert!(rt.find("public-account-0").is_some());
        assert!(rt.find("public-account-1").is_some());
        assert!(rt.state.github.review.is_none() && !rt.state.busy);
    }

    #[test]
    fn public_pagination_keeps_selections_and_clears_them_on_reset() {
        let mut ui = demo();
        public(&mut ui, "many");
        let mut rt = Runtime::new(ui, view, (840., 780.), Env::new(true, 1.));
        rt.frame(0.);
        let press = |rt: &mut Runtime<Ui>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!((0.0..840.).contains(&x) && (0.0..780.).contains(&y));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
        };
        assert!(rt.find("public-search").is_some());
        press(&mut rt, "public-repo-0");
        press(&mut rt, "public-next");
        assert!(rt.find("public-confirm").is_some());
        assert!(rt.find("public-repo-0").is_none());
        press(&mut rt, "public-repo-4");
        press(&mut rt, "public-prev");
        press(&mut rt, "public-repo-0");
        assert!(rt.find("public-confirm").is_some());
        press(&mut rt, "public-reset");
        assert!(rt.find("public-confirm").is_none());
    }

    #[test]
    fn public_device_cancel_clears_a_pending_connection() {
        let mut ui = demo();
        public(&mut ui, "repos");
        ui.busy = true;
        let mut rt = render(ui);
        click(&mut rt, "cancel-device");
        assert!(rt.find("public-login").is_some());
        assert!(rt.find("public-confirm").is_none());
        assert!(rt.state.github.review.is_none() && !rt.state.busy);
    }

    #[test]
    fn shared_modes_are_opt_in_and_preserve_private_setup_on_return() {
        let mut ui = demo();
        first_run(&mut ui, 2);
        let mut rt = render(ui);
        click(&mut rt, "auto-github");
        for (entry, back) in [("public-app", "leave-public"), ("shared-app", "manual-app")] {
            click(&mut rt, "other-options");
            click(&mut rt, entry);
            assert!(rt.find("connect-github").is_none());
            click(&mut rt, back);
            assert!(rt.find("organization-login").is_none());
            assert!(rt.find("connect-github").is_some());
            assert!(!rt.state.github.pool && rt.state.github.automatic);
        }
        click(&mut rt, "other-options");
        click(&mut rt, "back-private");
        assert!(rt.find("connect-github").is_some());
        assert!(!rt.state.busy);
    }

    #[test]
    fn saved_device_connections_offer_an_explicit_non_destructive_switch() {
        for public in [false, true] {
            let mut ui = demo();
            saved(&mut ui);
            let snap = ui.snapshot.as_mut().unwrap();
            snap.config.github.device_app = Some("acme-ci".into());
            snap.config.github.device_public = public;
            let original = snap.config.clone();
            open_setup(&mut ui, Some(true));
            let mut rt = render(ui);
            assert!(rt.find("device-again").is_some());
            assert!(rt.find("reconnect").is_some());
            assert!(rt.find("connect-github").is_none());
            click(&mut rt, "own-app");
            assert!(rt.find("connect-github").is_some());
            assert!(rt.find("organization-login").is_some());
            assert!(!rt.state.github.quick.saved);
            assert!(rt.state.snapshot.as_ref().unwrap().config == original);
        }
    }

    #[test]
    fn private_setup_can_reopen_check_and_cancel_without_saving() {
        for action in ["check-installation", "cancel-registration"] {
            let mut ui = demo();
            first_run(&mut ui, 2);
            ui.busy = true;
            ui.github.quick.demo_installation();
            let mut rt = render(ui);
            assert!(rt.find("reopen-installation").is_some());
            assert!(rt.find("finish").is_none());
            click(&mut rt, action);
            assert!(rt.state.github.review.is_none());
            assert_eq!(rt.state.busy, action == "check-installation");
            assert!(rt.find("check-installation").is_none());
            assert!(rt.find("reopen-installation").is_none());
            assert!(
                !rt.state
                    .snapshot
                    .as_ref()
                    .unwrap()
                    .config
                    .onboarding_completed
            );
        }
    }

    #[test]
    fn installed_app_entry_and_device_cancel_do_not_enable_runners() {
        let mut ui = demo();
        first_run(&mut ui, 2);
        ui.github.quick.demo_shared(false);
        let mut rt = render(ui);
        assert!(rt.find("github-app-link").is_some());
        assert!(rt.find("login-device").is_some());
        assert!(rt.find("install-shared").is_some());
        assert!(rt.find("connect-github").is_none());
        click(&mut rt, "manual-app");
        assert!(rt.find("connect-github").is_some());
        click(&mut rt, "other-options");
        click(&mut rt, "shared-app");
        assert!(rt.state.github.quick.shared);
        assert!(rt.find("login-device").is_some());
        let mut ui = demo();
        first_run(&mut ui, 2);
        ui.busy = true;
        ui.github.quick.demo_shared(true);
        let mut rt = render(ui);
        assert!(rt.find("copy-verify").is_some());
        click(&mut rt, "cancel-device");
        assert!(!rt.state.busy && rt.state.github.review.is_none());
        assert!(rt.find("login-device").is_some());
    }

    #[test]
    fn pool_opens_the_single_job_workflow_without_a_reusable_router() {
        let mut ui = demo();
        pool(&mut ui);
        let mut rt = render(ui);
        click(&mut rt, "pool-workflow");
        assert!(rt.state.tab == Tab::Router);
        assert!(rt.find("copy-label").is_some());
        assert!(rt.find("auto-caller").is_none());
        assert!(rt.find("auto-matrix").is_none());
        click(&mut rt, "new-test");
        assert!(rt.find("copy-test").is_some());
    }

    #[test]
    fn dashboard_repository_opens_matching_workflow_and_switches_templates() {
        let mut ui = demo();
        auto(&mut ui);
        let mut rt = render(ui);
        click(&mut rt, "repos");
        click(&mut rt, "setup-1");
        assert!(rt.state.tab == Tab::Router);
        assert_eq!(workflow::selected(&rt.state), Some("acme/api"));
        click(&mut rt, "use-ci");
        assert!(rt.find("auto-matrix").is_some());
        assert!(rt.find("auto-caller").is_some());
        click(&mut rt, "new-test");
        assert!(rt.find("check-run").is_some());
        click(&mut rt, "repo-next");
        assert_eq!(workflow::selected(&rt.state), Some("acme/private-web"));
        click(&mut rt, "priority");
        assert!(
            rt.find("configure-auto").is_none(),
            "active runners must drain first"
        );
        click(&mut rt, "workflow");
        assert!(rt.find("auto-caller").is_some());
    }

    #[test]
    fn changing_a_limit_survives_closing_the_fields_and_rechecking_the_engine() {
        let mut ui = demo();
        first_run(&mut ui, 3);
        ui.app_mode = false;
        ui.slots = TextEdit::new("");
        let mut rt = render(ui);
        click(&mut rt, "adjust");
        click(&mut rt, "slots-input");
        rt.paste("3");
        rt.frame(1. / 60.);
        assert_eq!(rt.state.slots.text, "3");
        click(&mut rt, "adjust");
        assert!(!rt.state.adjust_limits);
        prerequisites::suggest_limits(&mut rt.state);
        assert_eq!(rt.state.slots.text, "3");
    }

    #[test]
    fn missing_tools_open_the_right_install_guide_and_errors_stay_in_view() {
        let mut ui = demo();
        first_run(&mut ui, 1);
        ui.environment.as_mut().unwrap().runtimes = Runtimes::default();
        ui.install.tools.brew = false;
        ui.message = "Check the selected engine.".into();
        let mut rt = render(ui);
        let (_, y) = rt.find("setup-message").unwrap();
        assert!(y < 200.);
        assert!(rt.find("homebrew").is_some());
        click(&mut rt, "select-desktop");
        assert!(rt.find("docker-desktop").is_some());
        assert!(rt.find("setup-message").is_none());
        assert!(rt.find("homebrew").is_none());
        rt.state.install.tools.brew = true;
        click(&mut rt, "select-colima");
        assert!(rt.find("install-runtime").is_some());
        assert!(rt.find("next").is_none());
    }

    #[test]
    fn orbstack_setup_requires_a_reachable_engine_and_an_explicit_install() {
        for korean in [true, false] {
            let mut ui = demo();
            ui.korean = korean;
            first_run(&mut ui, 1);
            ui.install.tools.brew = true;
            let mut rt = render(ui);
            click(&mut rt, "select-orbstack");
            assert_eq!(rt.state.runtime, LinuxRuntime::OrbStack);
            assert!(rt.find("next").is_none() && rt.find("get-orbstack").is_some());
            click(&mut rt, "install-orbstack");
            assert!(rt.state.install.review && rt.state.install.selected.is_empty());
            click(&mut rt, "OrbStack");
            assert_eq!(
                rt.state.install.selected,
                [minirunner_host::tools::Package::OrbStack]
            );
            let r = &mut rt.state.environment.as_mut().unwrap().runtimes;
            r.orbstack = r.desktop;
            click(&mut rt, "tools-back");
            assert!(rt.find("start-runtime").is_some() && rt.find("next").is_none());
            rt.state
                .environment
                .as_mut()
                .unwrap()
                .runtimes
                .orbstack
                .running = true;
            click(&mut rt, "select-orbstack");
            assert!(rt.find("copy-orbstack-recovery").is_some());
            assert!(rt.find("copy-colima-recovery").is_none() && rt.find("next").is_none());
            rt.state
                .environment
                .as_mut()
                .unwrap()
                .runtimes
                .orbstack
                .reachable = true;
            click(&mut rt, "select-orbstack");
            assert!(rt.find("next").is_some());
            click(&mut rt, "select-desktop");
            assert!(rt.state.install.selected.is_empty());
        }
    }

    #[test]
    fn dashboard_recovery_uses_the_saved_engine_and_fixed_settings_can_change_it() {
        let mut ui = demo();
        let snap = ui.snapshot.as_mut().unwrap();
        snap.docker_unavailable = true;
        snap.config.runners.linux_runtime = LinuxRuntime::OrbStack;
        let rt = render(ui);
        assert!(rt.find("docker-retry").is_some());
        assert!(rt.find("start-saved-runtime").is_some());
        assert!(rt.find("copy-orbstack-recovery").is_some());
        assert!(rt.find("copy-colima-recovery").is_none());

        let mut ui = demo();
        fixed_active(&mut ui);
        let mut rt = render(ui);
        click(&mut rt, "change-engine");
        assert_eq!(rt.state.step, 1);
        assert!(rt.state.wizard && rt.state.mode.fixed);
        click(&mut rt, "select-orbstack");
        assert_eq!(rt.state.runtime, LinuxRuntime::OrbStack);
        assert_eq!(
            rt.state
                .snapshot
                .as_ref()
                .unwrap()
                .config
                .runners
                .linux_runtime,
            LinuxRuntime::Colima
        );
    }

    #[test]
    fn selected_engine_controls_advancement_and_saved_setup_can_cancel() {
        let mut ui = demo();
        first_run(&mut ui, 1);
        let mut rt = render(ui);
        assert!(rt.find("next").is_some());
        click(&mut rt, "select-desktop");
        assert!(rt.find("next").is_none());
        assert!(rt.find("start-runtime").is_some());
        click(&mut rt, "select-colima");
        assert!(rt.find("next").is_some());
        let mut ui = demo();
        saved(&mut ui);
        let mut rt = render(ui);
        assert!(rt.find("reconnect").is_some());
        assert!(rt.find("github-app-settings").is_none());
        click(&mut rt, "only-mac");
        assert!(rt.find("github-app-settings").is_some());
        click(&mut rt, "cancel-setup");
        assert!(!rt.state.wizard && rt.state.github.automatic);
    }
}
