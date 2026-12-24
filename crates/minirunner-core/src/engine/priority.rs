//! One host-side decision per ephemeral routing worker. Never mount the ledger
//! or credentials in a job. The only input from the runner is a shard count.
use super::*;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;

const BLACKSMITH_JOB_MILLS: u32 = 31 * 4; // 30 minute timeout plus rounding
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, serde::Deserialize)]
pub struct Reservations {
    pub local: u32,
    pub github: u32,
    pub external: u32,
}

impl Reservations {
    fn recent(db: &Connection, now: u64) -> rusqlite::Result<Self> {
        db.query_row(
            "SELECT coalesce(sum(local),0), coalesce(sum(github),0), coalesce(sum(external),0)
             FROM reservations WHERE stamp > ?1",
            [now.saturating_sub(120)],
            |row| {
                Ok(Self {
                    local: row.get(0)?,
                    github: row.get(1)?,
                    external: row.get(2)?,
                })
            },
        )
    }

    pub(super) fn read(root: &std::path::Path, now: u64) -> Option<Self> {
        let db = Connection::open_with_flags(
            root.join("usage.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .ok()?;
        db.busy_timeout(std::time::Duration::ZERO).ok()?;
        Self::recent(&db, now).ok()
    }
}

#[derive(Clone, Copy, Default)]
struct Limits {
    capacity: Capacity,
    wait: bool,
    local: u32,
    github: u32,
    external_usd: u32,
}

fn reserve(
    db: &mut Connection,
    worker: &str,
    now: u64,
    count: u32,
    limits: Limits,
) -> rusqlite::Result<Option<Reservations>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS reservations(
        worker TEXT PRIMARY KEY, period INTEGER NOT NULL, stamp INTEGER NOT NULL,
        local INTEGER NOT NULL, github INTEGER NOT NULL, external INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS period_idx ON reservations(period);
        CREATE INDEX IF NOT EXISTS reservation_time ON reservations(stamp)",
    )?;
    let (y, m) = crate::timeutil::year_month(now);
    let month = y * 100 + m as i32;
    if let Some((period, old)) = tx
        .query_row(
            "SELECT local,github,external,period FROM reservations WHERE worker=?1",
            [worker],
            |r| {
                Ok((
                    r.get::<_, i32>(3)?,
                    Reservations {
                        local: r.get(0)?,
                        github: r.get(1)?,
                        external: r.get(2)?,
                    },
                ))
            },
        )
        .optional()?
    {
        // A retried request must never reinstate revoked or expired spending.
        if period != month
            || old.github > limits.github
            || limits.capacity.github.is_some_and(|n| old.github > n)
            || limits.capacity.blacksmith.is_some_and(|n| old.external > n)
            || old.external > limits.external_usd.saturating_mul(1000) / BLACKSMITH_JOB_MILLS
            || old.local + old.github + old.external > count
        {
            return Ok(Some(Reservations::default()));
        }
        return Ok(Some(old));
    }
    let (used_gh,used_ext): (u32,u32) = tx.query_row(
        "SELECT coalesce(sum(github),0), coalesce(sum(external),0) FROM reservations WHERE period=?1",
        [month], |r| Ok((r.get(0)?,r.get(1)?)))?;
    let held = Reservations::recent(&tx, now)?;
    let room = |cap: Option<u32>, held| cap.map_or(u32::MAX, |n| n.saturating_sub(held));
    let local = count.min(limits.local.saturating_sub(held.local));
    let github = (count - local)
        .min(limits.github.saturating_sub(used_gh))
        .min(room(limits.capacity.github, held.github));
    let external = (count - local - github)
        .min(
            (limits.external_usd.saturating_mul(1000) / BLACKSMITH_JOB_MILLS)
                .saturating_sub(used_ext),
        )
        .min(room(limits.capacity.blacksmith, held.external));
    if limits.wait && local + github + external < count {
        // No partial debit while the caller is waiting for a fresh sample.
        return Ok(None);
    }
    tx.execute(
        "INSERT INTO reservations VALUES(?1,?2,?3,?4,?5,?6)",
        params![worker, month, now, local, github, external],
    )?;
    tx.commit()?;
    Ok(Some(Reservations {
        local,
        github,
        external,
    }))
}

impl lifecycle::Fleet {
    pub fn route_waiting(&self, now: u64) -> Result<(), String> {
        for worker in &self.workers {
            let dir = worker.work_dir.with_file_name("hooks");
            if dir.join("allocation.json").exists() {
                continue;
            }
            let file = match std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
                .open(dir.join("route-request"))
            {
                Ok(f) if f.metadata().is_ok_and(|m| m.is_file()) => f,
                _ => continue,
            };
            let requested = file
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|t| t.as_secs());
            let mut raw = String::new();
            if file.take(5).read_to_string(&mut raw).is_err() {
                continue;
            }
            let Ok(count) = raw.parse::<u32>() else {
                continue;
            };
            if !(1..=256).contains(&count) {
                continue;
            }
            let policy = &self.config.router;
            // This routing job releases its own slot before the build starts.
            let occupied = self
                .workers
                .iter()
                .filter(|w| {
                    w.id != worker.id
                        && (w.state != WorkerState::Idle || crate::runner::hook_status(w).is_some())
                })
                .count() as u32;
            let available = self
                .last_directive
                .max_concurrent()
                .saturating_sub(occupied);
            // Legacy worker requests must never spend against a second ledger
            // while the published slim policy owns hosted reservations.
            let active =
                policy.enabled && !policy.publish_state && !self.manual_pause && !self.draining;
            let hosted = self.config.default_overflow_label();
            let credit = if !policy.github_enabled {
                Some(0)
            } else if active
                && matches!(
                    hosted.as_str(),
                    "ubuntu-latest" | "ubuntu-22.04" | "ubuntu-24.04"
                )
            {
                self.verified_github_jobs(now)
            } else {
                None
            };
            let limits = Limits {
                capacity: self.capacity(now),
                wait: requested
                    .and_then(|at| now.checked_sub(at))
                    .is_some_and(|age| age < u64::from(policy.retry_seconds)),
                local: if active && policy.mac_enabled && !self.docker_unavailable {
                    available
                } else {
                    0
                },
                github: credit.unwrap_or(0),
                external_usd: if active
                    && policy.blacksmith_enabled
                    && credit.is_some()
                    && worker.registration.as_ref().is_some_and(|r| r.organization)
                {
                    policy.blacksmith_budget_usd
                } else {
                    0
                },
            };
            let a = if active {
                let mut db = Connection::open(self.work_root.join("usage.sqlite3"))
                    .map_err(|e| e.to_string())?;
                let Some(result) =
                    reserve(&mut db, &worker.id, now, count, limits).map_err(|e| e.to_string())?
                else {
                    continue;
                };
                result
            } else {
                Reservations::default()
            };
            let response = serde_json::json!({"local":a.local,"github":a.github,"external":a.external,"hosted":hosted,"count":count});
            // Do not follow links or truncate any file supplied by a worker.
            let tmp = dir.join(format!(
                ".allocation-{}",
                crate::manifest::generate_state().map_err(|e| e.to_string())?
            ));
            let f = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)
                .map_err(|e| e.to_string())?;
            serde_json::to_writer(f, &response).map_err(|e| e.to_string())?;
            std::fs::rename(tmp, dir.join("allocation.json")).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_and_organization_use_the_same_private_worker_protocol() {
        use crate::config::Scope;
        use crate::runner::{CommandSpawner, OnDemandJit};
        for scope in [Scope::Repo, Scope::Org] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let mut cfg = Config::default();
            cfg.github.scope = scope;
            cfg.github.target = if scope == Scope::Repo {
                "acme/api"
            } else {
                "acme"
            }
            .into();
            cfg.router.enabled = true;
            cfg.router.blacksmith_enabled = true;
            cfg.onboarding_completed = true;
            let mut fleet =
                lifecycle::Fleet::new(cfg, CommandSpawner::default(), OnDemandJit, root.clone())
                    .unwrap();
            let now = crate::timeutil::now_unix();
            fleet.set_billing(BillingUsage::Available {
                gross_amount: Some(11.20),
                net_amount: Some(0.),
                used_minutes: 0.,
                included_minutes: 2000.,
                percent: 0.,
            });
            fleet.billing_at = now;
            let hooks = root.join("mr-1/hooks");
            std::fs::create_dir_all(&hooks).unwrap();
            fleet.workers.push(Worker {
                registration: Some(crate::runner::Registration {
                    scope,
                    target: fleet.config.github.target.clone(),
                    runner_id: 1,
                    organization: scope == Scope::Org,
                }),
                id: "mr-1".into(),
                os: WorkerOs::Linux,
                state: WorkerState::Busy,
                memory_limit_mb: 1024,
                memory_used_mb: 0,
                work_dir: root.join("mr-1/_work"),
                job_name: Some("route".into()),
                started_unix: now,
                job_started_unix: Some(now),
                handle: String::new(),
                restart_when_done: false,
                runtime: crate::config::LinuxRuntime::Docker,
            });
            std::fs::write(hooks.join("route-request"), "6").unwrap();
            fleet.route_waiting(now).unwrap();
            let reply: serde_json::Value =
                serde_json::from_slice(&std::fs::read(hooks.join("allocation.json")).unwrap())
                    .unwrap();
            assert_eq!(
                reply,
                serde_json::json!({"count":6,"local":2,"github":3,"external":u32::from(scope == Scope::Org),"hosted":"ubuntu-latest"})
            );
            // Unavailable billing cannot authorize a paid fallback or revive a prior one.
            fleet.set_billing(BillingUsage::Unavailable {
                reason: "HTTP 404".into(),
            });
            std::fs::remove_file(hooks.join("allocation.json")).unwrap();
            fleet.route_waiting(now + 1).unwrap();
            let blocked: serde_json::Value =
                serde_json::from_slice(&std::fs::read(hooks.join("allocation.json")).unwrap())
                    .unwrap();
            assert_eq!(blocked["github"], 0);
            assert_eq!(blocked["external"], 0);
            // A worker retry after migrating must not replay the old allocation.
            fleet.config.router.publish_state = true;
            std::fs::remove_file(hooks.join("allocation.json")).unwrap();
            fleet.route_waiting(now + 1).unwrap();
            let retry: serde_json::Value =
                serde_json::from_slice(&std::fs::read(hooks.join("allocation.json")).unwrap())
                    .unwrap();
            assert_eq!(retry["github"], 0);
            assert_eq!(retry["external"], 0);
        }
    }

    #[test]
    fn capacity_is_shared_and_waiting_does_not_debit_the_month() {
        let root = tempfile::tempdir().unwrap();
        let mut db = Connection::open(root.path().join("usage.sqlite3")).unwrap();
        let now = 1_704_067_200;
        let mut limits = Limits {
            local: 2,
            github: 20,
            external_usd: 10,
            capacity: Capacity {
                github: Some(1),
                blacksmith: Some(1),
                ..Default::default()
            },
            wait: true,
        };
        assert_eq!(reserve(&mut db, "one", now, 5, limits).unwrap(), None);
        limits.wait = false;
        let expected = Some(Reservations {
            local: 2,
            github: 1,
            external: 1,
        });
        assert_eq!(
            reserve(&mut db, "one", now + 5, 5, limits).unwrap(),
            expected
        );
        assert_eq!(Reservations::read(root.path(), now + 5), expected);
        assert_eq!(
            reserve(&mut db, "two", now + 6, 5, limits).unwrap(),
            Some(Reservations::default())
        );
        assert_eq!(
            reserve(&mut db, "three", now + 125, 5, limits).unwrap(),
            expected
        );
        limits.github = 2;
        assert_eq!(
            reserve(&mut db, "four", now + 245, 5, limits)
                .unwrap()
                .unwrap()
                .github,
            0
        );
    }

    #[test]
    fn unavailable_providers_queue_the_remainder() {
        let mut db = Connection::open_in_memory().unwrap();
        let a = reserve(
            &mut db,
            "job",
            1_704_067_200,
            6,
            Limits {
                local: 2,
                github: 0,
                external_usd: 0,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            a,
            Reservations {
                local: 2,
                github: 0,
                external: 0
            }
        );
    }

    #[test]
    fn priority_shared_across_repos_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let run = |id: &str, ts, n| {
            reserve(
                &mut Connection::open(dir.path().join("usage.sqlite3")).unwrap(),
                id,
                ts,
                n,
                Limits {
                    local: 2,
                    github: 3,
                    external_usd: 1,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap()
        };
        let now = 1_704_067_200;
        let a = run("one", now, 6);
        assert_eq!(
            a,
            Reservations {
                local: 2,
                github: 3,
                external: 1
            }
        );
        assert_eq!(run("one", now, 6), a);
        assert_eq!(
            run("two", now, 12),
            Reservations {
                local: 0,
                github: 0,
                external: 7
            }
        );
        assert_eq!(
            run("three", now + 120, 6),
            Reservations {
                local: 2,
                github: 0,
                external: 0
            }
        );
        assert_eq!(run("four", now + 32 * 86400, 6), a);
    }
}
