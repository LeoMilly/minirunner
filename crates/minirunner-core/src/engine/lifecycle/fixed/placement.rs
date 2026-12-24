use super::*;
use crate::github::QueueSample;

struct Destination<'a> {
    target: Binding<'a>,
    idle: Vec<String>,
    protected: usize,
    served: u64,
    demand: usize,
    desired: usize,
}

impl<S: Spawner> Engine<S, OnDemandJit> {
    /// Only per-repository listeners need queue polling. GitHub itself selects
    /// a free listener for organization groups and single repositories.
    pub fn observe_fixed_queue(&mut self, name: String, sample: Option<QueueSample>, at: u64) {
        let g = &self.config.github;
        if g.fixed.as_ref().is_some_and(|f| f.per_repository())
            && bindings(g).iter().any(|b| b.name == name)
        {
            self.pool.observe_fixed(name, sample, at);
        }
    }

    pub(super) fn fixed_placements(
        &mut self,
        now: u64,
        outcome: &mut TickOutcome,
    ) -> Vec<(String, Registration)> {
        let limit = (outcome.directive.max_concurrent() as usize)
            .min(self.workers.len() + outcome.requested.len());
        let github = self.config.github.clone();
        let mut destinations = Vec::new();
        let mut available = limit;
        for target in bindings(&github) {
            let (demand, served) = self.pool.fixed_demand(target.name, now);
            let mut d = Destination {
                target,
                idle: Vec::new(),
                protected: 0,
                served,
                demand,
                desired: 0,
            };
            for w in self.workers.iter().filter(|w| {
                w.registration
                    .as_ref()
                    .is_some_and(|r| r.target == target.name)
            }) {
                // A recently started listener may still be connecting. Do not
                // move it while GitHub is assigning its first job.
                if w.state != WorkerState::Idle
                    || w.restart_when_done
                    || now.saturating_sub(w.started_unix) < 10
                {
                    available = available.saturating_sub(1);
                    d.protected += 1;
                    if w.state == WorkerState::Idle {
                        d.demand = d.demand.saturating_sub(1);
                    }
                } else {
                    d.idle.push(w.id.clone());
                }
            }
            destinations.push(d);
        }
        // Fill demand first, spreading simultaneous backlogs. When no eligible
        // jobs are queued leave warm listeners where they are. A switch under
        // contention is driven by actual job starts, not by the polling clock.
        for _ in 0..available {
            let index = destinations
                .iter()
                .enumerate()
                .min_by_key(|(_, d)| {
                    let waiting = d.demand > d.desired;
                    let warm = d.idle.len() > d.desired;
                    let assigned = d.protected + d.desired;
                    if waiting {
                        (0, assigned, d.served, !warm)
                    } else if warm {
                        (1, assigned, 0, false)
                    } else {
                        (2, assigned, d.served, false)
                    }
                })
                .map(|(i, _)| i);
            if let Some(i) = index {
                destinations[i].desired += 1;
            }
        }

        for destination in &destinations {
            for id in destination.idle.iter().skip(destination.desired) {
                match self.stop_idle(id) {
                    Ok(()) => outcome.stopped.push(id.clone()),
                    // The atomic hook claim wins a race with idle replacement.
                    Err(RunnerError::RefusingToStopBusy(_)) => {}
                    Err(err) => outcome.errors.push(err.to_string()),
                }
            }
        }
        let mut pending = Vec::new();
        for d in destinations {
            let needed = d.desired.saturating_sub(d.idle.len());
            let room = limit.saturating_sub(self.workers.len() + pending.len());
            for slot in d
                .target
                .slots
                .iter()
                .filter(|slot| !self.workers.iter().any(|w| w.id == slot.name()))
                .take(needed.min(room))
            {
                pending.push((slot.name(), registration(d.target, slot)));
            }
        }
        pending
    }
}
