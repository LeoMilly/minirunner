//! Use the same label matching and bounded workflow/job pagination as the
//! automatic pool. Only the gh child has access to the user's saved login.
use super::*;
use crate::config::{GithubConfig, Scope};
use crate::github::{
    GithubClient, GithubEndpoint, GithubError, HttpRequest, HttpResponse, HttpTransport,
    QueueSample,
};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::task::JoinSet;

#[derive(Default)]
pub struct QueuePoller {
    active: Option<(GithubConfig, String)>,
    pending: JoinSet<Reading>,
    next: usize,
    due: u64,
}

struct Reading {
    name: String,
    at: u64,
    sample: Option<QueueSample>,
    calls: u64,
}

struct Actions<'a> {
    tools: &'a Tools,
    prefix: String,
    calls: &'a AtomicU64,
}

#[async_trait::async_trait]
impl HttpTransport for Actions<'_> {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, GithubError> {
        let path = request
            .url
            .strip_prefix("https://api.github.com/")
            .filter(|p| {
                p.starts_with(&self.prefix)
                    && request.method == "GET"
                    && request.body.is_none()
                    && request.bearer_override.is_none()
            })
            .ok_or_else(|| GithubError::Transport("Invalid queue URL".into()))?;
        self.calls.fetch_add(1, Ordering::Relaxed);
        let raw = self
            .tools
            .api(path, false)
            .await
            .map_err(GithubError::Transport)?;
        Ok(HttpResponse {
            status: 200,
            body: String::from_utf8(raw.to_vec())
                .map_err(|_| GithubError::Parse("Invalid queue data".into()))?,
        })
    }
}

impl Tools {
    #[cfg(test)]
    pub(super) async fn sample_for_test(
        &self,
        name: &str,
        platform: &str,
    ) -> (Option<QueueSample>, u64) {
        let reading = self.scan(name.to_owned(), platform, 0).await;
        (reading.sample, reading.calls)
    }
    async fn scan(&self, name: String, platform: &str, at: u64) -> Reading {
        let calls = AtomicU64::default();
        let transport = Actions {
            tools: self,
            prefix: format!("repos/{name}/actions/runs"),
            calls: &calls,
        };
        let client = GithubClient::new(transport, GithubEndpoint::new(Scope::Repo, &name), 0.);
        let arch = if platform.ends_with("amd64") {
            "X64"
        } else {
            "ARM64"
        };
        let labels = ["self-hosted".to_owned(), "Linux".into(), arch.into()];
        let sample = timeout(Duration::from_secs(25), client.queue_sample(&labels))
            .await
            .ok()
            .and_then(Result::ok);
        Reading {
            name,
            at,
            sample,
            calls: calls.into_inner(),
        }
    }
}

impl QueuePoller {
    /// Never hold up the supervisor's pause, recovery or stop fences while gh
    /// is running. At most one repository is scanned at a time across the Mac.
    pub fn poll(
        &mut self,
        config: &Config,
        now: u64,
    ) -> Option<(String, Option<QueueSample>, u64)> {
        let g = &config.github;
        if !g.fixed.as_ref().is_some_and(|f| f.per_repository()) {
            *self = Self::default();
            return None;
        }
        let platform = &config.runners.container_platform;
        if self
            .active
            .as_ref()
            .is_none_or(|(old, arch)| old != g || arch != platform)
        {
            *self = Self {
                active: Some((g.clone(), platform.clone())),
                ..Default::default()
            };
        }
        if let Some(result) = self.pending.try_join_next() {
            let reading = result.ok()?;
            // Space requests according to actual pagination cost. Back off on
            // errors, and discard the affected repository's last observation.
            let delay = (reading.calls * 2).max(if reading.sample.is_none() { 12 } else { 4 });
            self.due = reading.at.saturating_add(delay);
            return Some((reading.name, reading.sample, reading.at));
        }
        if self.pending.is_empty() && (now >= self.due || self.due - now > 60) {
            let targets = crate::fixed::bindings(g);
            let name = targets[self.next % targets.len()].name.to_owned();
            self.next = (self.next + 1) % targets.len();
            let platform = platform.clone();
            self.pending
                .spawn(async move { Tools::default().scan(name, &platform, now).await });
        }
        None
    }
}
