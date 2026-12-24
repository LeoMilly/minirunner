//! A fixed listener survives job completion. Only its container and scratch
//! directory are disposable. Never send its runner ID to the JIT cleanup path.
mod placement;
use super::*;
use crate::fixed::{bindings, Binding, Identity};
use crate::runner::{completing, docker_args, docker_command};

pub(super) fn matches_config(cfg: &Config, w: &Worker) -> bool {
    match &cfg.github.fixed {
        None => !w.id.starts_with("mr-fixed-"),
        Some(_) => {
            w.os == WorkerOs::Linux
                && w.runtime == cfg.runners.linux_runtime
                && bindings(&cfg.github).into_iter().any(|target| {
                    target.slots.iter().any(|slot| {
                        slot.name() == w.id
                            && w.registration.as_ref() == Some(&registration(target, slot))
                    })
                })
        }
    }
}

fn registration(target: Binding<'_>, slot: &Identity) -> Registration {
    Registration {
        scope: target.scope(),
        target: target.name.to_owned(),
        runner_id: slot.runner_id,
        organization: target.group.is_some(),
    }
}

impl Fleet {
    // Docker may have accepted run -d immediately before the supervisor
    // crashed. Adopt exactly our named and labelled listener in that window.
    pub(super) fn recover_fixed(&mut self) -> Result<(), String> {
        for (target, slot) in bindings(&self.config.github)
            .into_iter()
            .flat_map(|b| b.slots.iter().map(move |s| (b, s)))
        {
            let id = slot.name();
            let root = self.work_root.join(&id);
            if !root.exists() || self.workers.iter().any(|w| w.id == id) {
                continue;
            }
            let runtime = self.config.runners.linux_runtime;
            let query = crate::runner::read_tool(
                docker_command(&self.spawner.docker_bin).args(docker_args(
                    runtime,
                    &[
                        "container",
                        "ls",
                        "--no-trunc",
                        "--filter",
                        &format!("name=^/minirunner-{id}$"),
                        "--filter",
                        &format!("label=com.minirunner.worker={id}"),
                        "--format",
                        "{{.ID}}",
                    ],
                )),
                5,
            )
            .ok_or("Start Docker to recover existing fixed runners.")?;
            let handle = query.trim().to_owned();
            if handle.is_empty() {
                fs::remove_dir_all(root).map_err(|e| e.to_string())?;
            } else if handle.len() == 64 && handle.bytes().all(|b| b.is_ascii_hexdigit()) {
                self.workers.push(Worker {
                    id,
                    os: WorkerOs::Linux,
                    state: WorkerState::Pending,
                    runtime,
                    registration: Some(registration(target, slot)),
                    memory_limit_mb: u64::from(self.config.runners.container_memory_gb) * 1024,
                    memory_used_mb: 0,
                    work_dir: root.join("_work"),
                    job_name: None,
                    job_started_unix: None,
                    started_unix: crate::timeutil::now_unix(),
                    handle,
                    restart_when_done: false,
                });
            } else {
                return Err("Cannot safely identify a fixed listener.".into());
            }
        }
        Ok(())
    }

    pub fn fixed_cycle(
        &mut self,
        sample: Sample,
        access: Result<(), String>,
    ) -> Result<(), String> {
        // Retry a failed or ambiguous docker run without wiping a live listener.
        // A stopped Docker engine at login should never require a daemon restart.
        if !self.docker_unavailable {
            self.recover_fixed()?;
        }
        let suspend = access.is_err()
            || self.manual_pause
            || self.draining
            || !self.config.onboarding_completed;
        let mut problems = Vec::new();
        for worker in &self.workers {
            if let Err(err) =
                crate::runner::suspend_fixed(worker, suspend || worker.restart_when_done)
            {
                problems.push(format!(
                    "Cannot change listener state for {}: {err}",
                    worker.id
                ));
            }
        }
        self.reconcile_fixed(
            sample,
            if problems.is_empty() {
                access
            } else {
                Err(problems.join(" · "))
            },
        )
    }
}

impl<S: Spawner> Engine<S, OnDemandJit> {
    fn reconcile_fixed(
        &mut self,
        sample: Sample,
        access: Result<(), String>,
    ) -> Result<(), String> {
        if self.config.github.fixed.is_none() {
            return Err("Fixed runners are not configured.".into());
        }
        let now = sample.at_unix;
        let mut events = Vec::new();
        let old = self.workers.clone();
        for w in &mut self.workers {
            if let Some((job, ..)) = hook_status(w) {
                if matches!(w.state, WorkerState::Idle | WorkerState::Pending) {
                    events.push(JobEvent::Start {
                        worker_id: w.id.clone(),
                        job_name: if job.is_empty() {
                            "GitHub Actions".into()
                        } else {
                            job
                        },
                    });
                }
            } else if completing(w) {
                // Keep the atomic stop fence closed while the result is uploaded.
                // A subsequent start can immediately reuse this listener.
                w.state = WorkerState::Pending;
                w.job_started_unix = None;
                w.job_name = None;
            } else if matches!(w.state, WorkerState::Busy | WorkerState::Draining) {
                events.push(JobEvent::Finish {
                    worker_id: w.id.clone(),
                });
            } else {
                w.state = WorkerState::Idle;
            }
        }
        // A failed visibility check should drain in-flight work. Don't write
        // the manual pause marker: recheck automatically after a network loss.
        let mut outcome = self.tick_with_access(
            TickInput {
                now,
                sample,
                events,
            },
            access.is_ok() && self.config.onboarding_completed,
        );
        let pending = if !self.docker_unavailable
            && outcome.directive.accept_jobs()
            && self.fixed_retry_at <= now
        {
            self.fixed_placements(now, &mut outcome)
        } else {
            self.pool.invalidate();
            Vec::new()
        };
        let mut errors = outcome.errors;
        errors.extend(access.err());
        self.persist().map_err(|e| e.to_string())?;
        for w in old {
            if !self.workers.iter().any(|live| live.id == w.id) && matches_config(&self.config, &w)
            {
                if !outcome.stopped.contains(&w.id) && outcome.directive.accept_jobs() {
                    self.fixed_retry_at = now.saturating_add(30);
                    errors.push(format!(
                        "{} exited unexpectedly. Retrying in 30 seconds.",
                        w.id
                    ));
                }
                if let Err(e) = fs::remove_dir_all(self.work_root.join(&w.id)) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        errors.push(e.to_string());
                    }
                }
            }
        }
        if self.fixed_retry_at > now && outcome.directive.accept_jobs() {
            if !errors.is_empty() {
                self.last_error = Some(errors.join(" · "));
            }
            return Ok(());
        }
        for (id, reg) in pending {
            if self.work_root.join("paused").exists()
                || self.work_root.join("stop-request").exists()
            {
                break;
            }
            let result = self.launch(
                id,
                WorkerOs::Linux,
                now,
                vec!["self-hosted".into()],
                String::new(),
                Some(reg),
            );
            match result {
                Ok(w) => {
                    self.workers.push(w);
                    self.persist().map_err(|e| e.to_string())?;
                }
                Err(e) => {
                    errors.push(e.to_string());
                    self.fixed_retry_at = now.saturating_add(30);
                }
            }
        }
        self.last_error = (!errors.is_empty()).then(|| errors.join(" · "));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::MockSpawner;
    use std::path::Path;

    fn engine(tmp: &Path) -> Engine<MockSpawner, OnDemandJit> {
        let mut c = crate::fixed::test_config();
        c.cache.root_dir = tmp.join("cache").display().to_string();
        Engine::new(c, MockSpawner::default(), OnDemandJit, tmp.join("work")).unwrap()
    }

    fn step(e: &mut Engine<MockSpawner, OnDemandJit>, at: u64) {
        e.reconcile_fixed(Sample::healthy(at), Ok(())).unwrap();
        assert_eq!(e.snapshot().last_error, None);
    }

    fn shared(tmp: &Path, count: u32, org: bool) -> Engine<MockSpawner, OnDemandJit> {
        let mut cfg = crate::fixed::test_shared(count, org);
        cfg.cache.root_dir = tmp.join("cache").display().to_string();
        Engine::new(cfg, MockSpawner::default(), OnDemandJit, tmp.join("work")).unwrap()
    }

    fn demand(e: &mut Engine<MockSpawner, OnDemandJit>, name: &str, n: usize, now: u64) {
        e.observe_fixed_queue(
            name.into(),
            Some(crate::github::QueueSample {
                local: n,
                hosted: Some(Default::default()),
            }),
            now,
        );
    }

    fn running(e: &Engine<MockSpawner, OnDemandJit>, name: &str) -> usize {
        e.workers
            .iter()
            .filter(|w| w.registration.as_ref().unwrap().target == name)
            .count()
    }

    #[test]
    fn queue_failure_invalidates_only_the_failed_sample_and_late_reads_do_not_replay_starts() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = shared(tmp.path(), 1, false);
        demand(&mut e, "acme/web", 1, 100);
        step(&mut e, 100);
        let claim = e.workers[0]
            .work_dir
            .with_file_name("hooks")
            .join("claimed");
        fs::create_dir_all(&claim).unwrap();
        step(&mut e, 105);
        demand(&mut e, "acme/web", 8, 102);
        assert_eq!(e.snapshot().repositories[0].queued, 0);
        demand(&mut e, "acme/api", 1, 106);
        e.observe_fixed_queue("acme/api".into(), None, 110);
        assert!(e.snapshot().last_error.unwrap().contains("acme/api"));
        assert_eq!(e.snapshot().repositories[1].sampled_at, None);
        fs::remove_dir_all(claim).unwrap();
        demand(&mut e, "acme/api", 1, 112);
        step(&mut e, 112);
        assert_eq!(running(&e, "acme/api"), 1);
    }

    #[test]
    fn per_repository_switches_only_idle_identities_and_counts_busy_slots_globally() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = shared(tmp.path(), 2, false);
        step(&mut e, 100);
        assert_eq!((running(&e, "acme/web"), running(&e, "acme/api")), (1, 1));
        let first = e.workers[0].clone();
        let claim = first.work_dir.with_file_name("hooks").join("claimed");
        fs::create_dir_all(&claim).unwrap();
        demand(&mut e, "acme/mobile", 7, 101);
        step(&mut e, 101);
        assert_eq!(e.workers.len(), 2);
        assert_eq!(running(&e, "acme/mobile"), 0);
        step(&mut e, 111);
        assert_eq!(e.workers.len(), 2);
        assert_eq!(running(&e, "acme/mobile"), 1);
        assert_eq!(e.workers[0].id, first.id);
        assert_eq!(e.workers[0].state, WorkerState::Busy);
        assert_eq!(e.snapshot().repositories.len(), 3);
        assert_eq!(e.snapshot().repositories[2].queued, 7);
        fs::remove_dir_all(claim).unwrap();
        step(&mut e, 112);
        assert_eq!(running(&e, "acme/mobile"), 2);
        assert_eq!(e.workers.len(), 2);
        assert!(e.workers.iter().all(|w| matches_config(&e.config, w)));
        let mut wrong = e.workers[0].clone();
        wrong.registration.as_mut().unwrap().target = "acme/web".into();
        assert!(!matches_config(&e.config, &wrong));
        let launches = e.spawner.spawned.len();
        step(&mut e, 190);
        demand(&mut e, "acme/api", 8, 100);
        step(&mut e, 191);
        assert_eq!(e.spawner.spawned.len(), launches);
        demand(&mut e, "acme/api", 1, 192);
        step(&mut e, 192);
        assert_eq!(e.workers.len(), 2);
        assert_eq!(running(&e, "acme/api"), 1);
        e.pause();
        step(&mut e, 193);
        assert!(e.workers.is_empty());
    }

    #[test]
    fn first_waiting_repository_can_use_the_entire_mac_and_later_demand_is_fair() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = shared(tmp.path(), 1, false);
        demand(&mut e, "acme/mobile", 2, 100);
        step(&mut e, 100);
        assert_eq!(running(&e, "acme/mobile"), 1);
        let claim = e.workers[0]
            .work_dir
            .with_file_name("hooks")
            .join("claimed");
        fs::create_dir_all(&claim).unwrap();
        step(&mut e, 111);
        demand(&mut e, "acme/web", 1, 112);
        step(&mut e, 112);
        assert_eq!(running(&e, "acme/mobile"), 1);
        fs::remove_dir_all(claim).unwrap();
        step(&mut e, 113);
        assert_eq!(running(&e, "acme/web"), 1);
        assert_eq!(e.workers.len(), 1);
        step(&mut e, 130);
        assert_eq!(e.spawner.spawned.len(), 2);
        e.reconcile_fixed(Sample::healthy(131), Err("access".into()))
            .unwrap();
        assert!(e.workers.is_empty());
    }

    #[test]
    fn group_uses_organization_registrations_and_ignores_repository_polling() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = shared(tmp.path(), 2, true);
        step(&mut e, 100);
        demand(&mut e, "acme/mobile", 5, 110);
        step(&mut e, 120);
        assert_eq!(e.workers.len(), 2);
        assert!(e.workers.iter().all(|w| matches_config(&e.config, w)
            && w.registration.as_ref().is_some_and(|r| r.organization
                && r.scope == crate::config::Scope::Org
                && r.target == "acme")));
        assert_eq!(e.spawner.spawned.len(), 2);
        for plan in &e.spawner.spawned {
            let LaunchPlan::Fixed {
                storage_id,
                repositories,
                ..
            } = plan
            else {
                panic!()
            };
            assert_eq!(storage_id, "org-77-6");
            assert_eq!(repositories.len(), 3);
        }
        e.reconcile_fixed(Sample::healthy(121), Err("policy changed".into()))
            .unwrap();
        assert!(e.workers.is_empty());
        assert!(e.snapshot().paused);
    }

    #[test]
    fn fixed_listener_count_grows_and_shrinks_on_drained_fleets() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        for count in [1, 4, crate::config::MAX_RUNNERS, 2, 1] {
            let mut next = crate::fixed::test_config_with_count(count);
            next.cache.root_dir.clone_from(&e.config.cache.root_dir);
            e.apply_config(next).unwrap();
            e.resume();
            step(&mut e, 1);
            let mut sample = Sample::healthy(2);
            sample.cpu_percent = 27.;
            e.reconcile_fixed(sample, Ok(())).unwrap();
            assert_eq!(e.snapshot().max_concurrent, count);
            assert_eq!(e.snapshot().idle_slots, count);
            assert_eq!(e.workers.len(), count as usize);
            for (i, w) in e.workers.iter().enumerate() {
                assert_eq!(w.registration.as_ref().unwrap().runner_id, i as u64 + 1);
            }
            e.pause();
            step(&mut e, 3);
            assert!(e.workers.is_empty());
        }
    }

    #[test]
    fn fixed_count_remains_a_ceiling_when_memory_or_disk_limits_are_reached() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        let mut config = crate::fixed::test_config_with_count(8);
        config.cache.root_dir.clone_from(&e.config.cache.root_dir);
        e.apply_config(config).unwrap();
        let mut sample = Sample::healthy(1);
        sample.available_memory_gb = 7.;
        e.reconcile_fixed(sample, Ok(())).unwrap();
        assert_eq!(e.workers.len(), 3);
        step(&mut e, 2);
        assert_eq!(e.workers.len(), 8);
        let mut low = Sample::healthy(3);
        low.disk_free_gb = 5.;
        e.reconcile_fixed(low, Ok(())).unwrap();
        assert!(e.workers.is_empty());
        assert_eq!(e.config.runners.max_concurrent, 8);
    }

    #[test]
    fn two_listeners_reuse_the_same_registrations_with_no_jit_or_third_listener() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        step(&mut e, 100);
        assert_eq!(e.workers.len(), 2);
        for (i, plan) in e.spawner.spawned.iter().enumerate() {
            let LaunchPlan::Fixed {
                linux,
                identity,
                storage_id,
                ..
            } = plan
            else {
                panic!("expected persistent listener")
            };
            assert_eq!(identity.runner_id, i as u64 + 1);
            assert_eq!(storage_id, "11");
            assert!(linux.jit_config.is_empty());
            assert_eq!(identity.name(), linux.worker_id);
            assert_eq!(identity.name(), e.workers[i].id);
        }
        let claims = e
            .workers
            .iter()
            .map(|w| w.work_dir.with_file_name("hooks").join("claimed"))
            .collect::<Vec<_>>();
        for dir in &claims {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("job"), "build").unwrap();
        }
        step(&mut e, 110);
        assert_eq!(e.snapshot().active_slots, 2);
        assert_eq!(e.snapshot().free_slots, 0);
        fs::remove_dir_all(&claims[0]).unwrap();
        step(&mut e, 111);
        assert_eq!(e.snapshot().idle_slots, 1);
        assert_eq!(e.snapshot().active_slots, 1);
        fs::create_dir(&claims[0]).unwrap();
        fs::write(claims[0].join("job"), "next").unwrap();
        step(&mut e, 113);
        assert_eq!(e.snapshot().distribution.local, 3);
        assert_eq!(e.spawner.spawned.len(), 2);
        assert!(e.spawner.wiped.is_empty());
        e.pause();
        step(&mut e, 120);
        assert_eq!(e.workers.len(), 2);
        assert!(e.workers.iter().all(|w| w.state == WorkerState::Draining));
        for dir in &claims {
            fs::remove_dir_all(dir).unwrap();
        }
        step(&mut e, 121);
        assert!(e.workers.is_empty());
        assert_eq!(e.spawner.stopped.len(), 2);
        e.resume();
        step(&mut e, 124);
        assert_eq!(e.spawner.spawned[..2], e.spawner.spawned[2..]);
        assert!(e
            .workers
            .iter()
            .all(|w| matches_config(e.config(), w) && !matches_config(&Config::default(), w)));
    }

    #[test]
    fn engine_outage_preserves_fixed_identities_and_waits_for_an_explicit_resume_if_paused() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        e.config.runners.linux_runtime = crate::config::LinuxRuntime::OrbStack;
        e.set_docker_available(false);
        step(&mut e, 100);
        assert!(e.workers.is_empty() && e.snapshot().docker_unavailable);
        assert_eq!(e.snapshot().free_slots, 0);
        assert!(!e.manually_paused());
        e.set_docker_available(true);
        step(&mut e, 110);
        step(&mut e, 112);
        let ids = e.workers.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        assert_eq!(e.snapshot().free_slots, 2);
        e.set_docker_available(false);
        e.spawner.alive = false;
        step(&mut e, 114);
        assert_eq!(e.snapshot().free_slots, 0);
        assert_eq!(e.workers.len(), 2);
        e.spawner.alive = true;
        e.set_docker_available(true);
        step(&mut e, 120);
        assert_eq!(e.snapshot().free_slots, 2);
        assert_eq!(e.spawner.spawned.len(), 2);
        assert_eq!(
            ids,
            e.workers.iter().map(|w| w.id.clone()).collect::<Vec<_>>()
        );
        e.set_docker_available(false);
        e.pause();
        step(&mut e, 125);
        assert!(e.spawner.stopped.is_empty() && e.spawner.wiped.is_empty());
        e.set_docker_available(true);
        step(&mut e, 130);
        assert!(e.manually_paused() && e.workers.is_empty());
        assert_eq!(e.spawner.stopped.len(), 2);
        assert_eq!(e.spawner.spawned.len(), 2);
    }

    #[test]
    fn switching_modes_immediately_replaces_the_label_and_workflow_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        let fixed = e.config.clone();
        assert_eq!(e.snapshot().mac_label, "self-hosted");
        assert_eq!(e.snapshot().overflow_label, "self-hosted");
        e.apply_config(Config::default()).unwrap();
        assert_eq!(e.snapshot().mac_label, "minirunner-linux");
        assert_eq!(e.snapshot().overflow_label, "ubuntu-latest");
        e.set_credential_flags(true, true);
        e.apply_config(fixed).unwrap();
        assert!(!e.snapshot().credentials.app_key_configured);
        for now in 10..12 {
            let snap = e.snapshot();
            assert_eq!(snap.route_yaml, "runs-on: self-hosted");
            assert_eq!(snap.mac_label, "self-hosted");
            assert_eq!(snap.overflow_label, "self-hosted");
            assert_eq!(e.offline_payload(now).overflow_label, "self-hosted");
            step(&mut e, now);
        }
    }

    #[test]
    fn failed_listener_does_not_cause_a_tight_restart_loop() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        step(&mut e, 100);
        e.spawner.alive = false;
        e.reconcile_fixed(Sample::healthy(101), Ok(())).unwrap();
        assert!(e.workers.is_empty());
        assert!(e
            .snapshot()
            .last_error
            .unwrap()
            .contains("exited unexpectedly"));
        e.spawner.alive = true;
        e.reconcile_fixed(Sample::healthy(127), Ok(())).unwrap();
        assert!(e.workers.is_empty());
        step(&mut e, 131);
        assert_eq!(e.workers.len(), 2);
    }

    #[test]
    fn access_failure_or_a_lost_identity_cannot_enable_another_target() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = engine(tmp.path());
        step(&mut e, 1);
        let mut wrong = e.config.clone();
        wrong.github.target = "acme/other".into();
        assert!(!matches_config(&wrong, &e.workers[0]));
        let claim = e.workers[0]
            .work_dir
            .with_file_name("hooks")
            .join("claimed");
        fs::create_dir_all(&claim).unwrap();
        e.reconcile_fixed(Sample::healthy(2), Err("private check failed".into()))
            .unwrap();
        assert_eq!(e.workers.len(), 1);
        assert_eq!(e.workers[0].state, WorkerState::Draining);
        assert!(!e.manually_paused());
        assert_eq!(e.snapshot().pause_reason.as_deref(), Some("github_access"));
        assert_eq!(
            e.snapshot().last_error.as_deref(),
            Some("private check failed")
        );
        fs::remove_dir_all(claim).unwrap();
        e.reconcile_fixed(Sample::healthy(3), Err("offline".into()))
            .unwrap();
        assert!(e.workers.is_empty());
        assert!(!e.work_root.join("paused").exists());
        step(&mut e, 4);
        assert_eq!(e.workers.len(), 2);
        step(&mut e, 5);
        assert_eq!(e.snapshot().free_slots, 2);
    }
}
