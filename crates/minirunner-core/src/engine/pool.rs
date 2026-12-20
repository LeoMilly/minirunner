//! One shared admission queue. GitHub still owns assignment of individual jobs.
use super::*;
use crate::config::GithubConfig;
use crate::github::{HostedJobs, QueueSample};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, serde::Deserialize, Default)]
pub struct RepoView {
    pub name: String,
    pub queued: usize,
    pub running: usize,
    pub completed: u64,
    pub minutes: u64,
    pub weight: u32,
}
struct Observation {
    at: u64,
    sample: QueueSample,
    // Once a worker starts or fails registration, rescan before using this
    // demand again. Keep the actual API reading for display and hosted limits.
    suppressed: bool,
}

pub(super) struct Activity {
    pub at: u64,
    pub local: usize,
    pub hosted: HostedJobs,
}

#[derive(Default)]
pub(super) struct Pool {
    next: usize,
    queue: BTreeMap<String, Observation>,
    served: BTreeMap<String, u64>,
    totals: BTreeMap<String, (u64, u64)>,
}
impl Pool {
    pub(super) fn scan(&mut self, repos: &[String]) -> String {
        let repo = repos[self.next % repos.len()].clone();
        self.next = (self.next + 1) % repos.len();
        repo
    }
    pub(super) fn suppress(&mut self, repo: &str) {
        if let Some(obs) = self.queue.get_mut(repo) {
            obs.suppressed = true;
        }
    }
    pub(super) fn invalidate(&mut self) {
        self.queue.clear();
    }
    pub(super) fn observe(&mut self, repo: String, sample: Option<QueueSample>, at: u64) {
        if let Some(sample) = sample {
            self.queue.insert(
                repo,
                Observation {
                    at,
                    sample,
                    suppressed: false,
                },
            );
        } else {
            self.queue.remove(&repo);
        }
    }
    pub(super) fn activity(&self, config: &GithubConfig, now: u64) -> Option<Activity> {
        if config.scope != crate::config::Scope::Repo {
            return None;
        }
        let repos = if config.repositories.is_empty() {
            std::slice::from_ref(&config.target)
        } else {
            config.repositories.as_slice()
        };
        let mut all = Activity {
            at: now,
            local: 0,
            hosted: HostedJobs::default(),
        };
        for repo in repos {
            let obs = self.queue.get(repo)?;
            if now.checked_sub(obs.at)? > 60 {
                return None;
            }
            let jobs = obs.sample.hosted?;
            all.at = all.at.min(obs.at);
            all.local += obs.sample.local;
            all.hosted.github.running += jobs.github.running;
            all.hosted.github.queued += jobs.github.queued;
            all.hosted.blacksmith.running += jobs.blacksmith.running;
            all.hosted.blacksmith.queued += jobs.blacksmith.queued;
        }
        Some(all)
    }
    pub(super) fn choose(
        &mut self,
        config: &GithubConfig,
        workers: &[Worker],
        now: u64,
    ) -> Option<String> {
        let repo = config
            .repositories
            .iter()
            .filter(|name| {
                let Some(obs) = self.queue.get(*name) else {
                    return false;
                };
                !obs.suppressed
                    && obs.at <= now
                    && now - obs.at <= 60
                    && obs.sample.local
                        > workers
                            .iter()
                            .filter(|w| {
                                matches!(w.state, WorkerState::Pending | WorkerState::Idle)
                                    && w.registration.as_ref().is_some_and(|r| r.target == **name)
                            })
                            .count()
            })
            .min_by_key(|name| self.served.get(*name).copied().unwrap_or(0))?
            .clone();
        let weight = config.weights.get(&repo).copied().unwrap_or(1);
        *self.served.entry(repo.clone()).or_default() += 2520 / u64::from(weight);
        Some(repo)
    }
    pub(super) fn views(&self, cfg: &GithubConfig, workers: &[Worker]) -> Vec<RepoView> {
        cfg.repositories
            .iter()
            .map(|name| {
                let (completed, minutes) = self.totals.get(name).copied().unwrap_or_default();
                RepoView {
                    name: name.clone(),
                    completed,
                    minutes,
                    weight: cfg.weights.get(name).copied().unwrap_or(1),
                    queued: self.queue.get(name).map_or(0, |x| x.sample.local),
                    running: workers
                        .iter()
                        .filter(|w| {
                            matches!(w.state, WorkerState::Busy | WorkerState::Draining)
                                && w.registration.as_ref().is_some_and(|r| &r.target == name)
                        })
                        .count(),
                }
            })
            .collect()
    }
    pub(super) fn record(
        &mut self,
        root: &std::path::Path,
        repo: &str,
        job: Option<(&str, u64)>,
    ) -> rusqlite::Result<()> {
        if job.is_none() && self.totals.contains_key(repo) {
            return Ok(());
        }
        let db = rusqlite::Connection::open(root.join("usage.sqlite3"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS local_jobs(worker TEXT PRIMARY KEY, repo TEXT NOT NULL, minutes INTEGER NOT NULL);CREATE INDEX IF NOT EXISTS jobs_repo ON local_jobs(repo)")?;
        if let Some((id, seconds)) = job {
            db.execute(
                "INSERT OR IGNORE INTO local_jobs VALUES (?1,?2,?3)",
                rusqlite::params![id, repo, seconds.max(1).div_ceil(60)],
            )?;
        }
        self.totals.insert(
            repo.into(),
            db.query_row(
                "SELECT count(*),coalesce(sum(minutes),0) FROM local_jobs WHERE repo=?1",
                [repo],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weighted_fair_and_expiring() {
        let mut pool = Pool::default();
        let mut g = GithubConfig {
            repositories: vec!["a/x".into(), "a/y".into()],
            ..Default::default()
        };
        g.weights.insert("a/x".into(), 2);
        for name in &g.repositories {
            pool.observe(
                name.clone(),
                Some(QueueSample {
                    local: 10,
                    hosted: None,
                }),
                1,
            );
        }
        let names: Vec<_> = (0..6).map(|_| pool.choose(&g, &[], 1).unwrap()).collect();
        assert_eq!(names.iter().filter(|x| *x == "a/x").count(), 4);
        assert!(pool.choose(&g, &[], 62).is_none());
    }
    #[test]
    fn admission_suppression_preserves_queue_observation() {
        let mut pool = Pool::default();
        let g = GithubConfig {
            scope: crate::config::Scope::Repo,
            repositories: vec!["a/x".into()],
            ..Default::default()
        };
        let sample = || {
            Some(QueueSample {
                local: 3,
                hosted: Some(HostedJobs::default()),
            })
        };
        pool.observe("a/x".into(), sample(), 10);
        pool.suppress("a/x");
        assert_eq!(pool.views(&g, &[])[0].queued, 3);
        assert_eq!(pool.activity(&g, 50).unwrap().local, 3);
        assert!(pool.choose(&g, &[], 50).is_none());
        assert!(pool.activity(&g, 71).is_none());
        pool.observe("a/x".into(), sample(), 71);
        assert_eq!(pool.choose(&g, &[], 71).as_deref(), Some("a/x"));
        pool.invalidate();
        assert!(pool.activity(&g, 71).is_none());
        assert!(pool.choose(&g, &[], 71).is_none());
    }
    #[test]
    fn durable_totals_are_idempotent() {
        let root = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            Pool::default()
                .record(root.path(), "a/x", Some(("mr-a", 61)))
                .unwrap();
        }
        let mut pool = Pool::default();
        pool.record(root.path(), "a/x", None).unwrap();
        assert_eq!(pool.totals["a/x"], (1, 2));
    }
}
