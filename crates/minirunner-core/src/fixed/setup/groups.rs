use super::*;
use crate::fixed::{Group, RepositoryRef, Review, Selection};
use std::collections::HashSet;

const ACCESS: &str = "Cannot read the organization runner group. Check its name, admin:org access in GitHub CLI and the organization's Actions policy.";
const POLICY: &str =
    "Choose a non-inherited runner group with Selected repositories and public access disabled.";
const CHANGED: &str =
    "The runner group or its selected private repositories changed. Review setup again.";

// Do not infer an allowlist from the first page. A truncated list, a duplicate
// or a change in the total while reading it invalidates the entire review.
impl Tools {
    async fn pages<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        field: &str,
    ) -> Result<Vec<T>, String> {
        let mut items = Vec::new();
        let mut total = None;
        for page in 1.. {
            let raw = self
                .api(&format!("{path}?per_page=100&page={page}"), false)
                .await
                .map_err(|_| ACCESS)?;
            let mut response: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|_| ACCESS)?;
            let count = response["total_count"].as_u64().ok_or(ACCESS)? as usize;
            let batch: Vec<T> =
                serde_json::from_value(response[field].take()).map_err(|_| ACCESS)?;
            if total.replace(count).is_some_and(|n| n != count)
                || items.len() + batch.len() > count
                || (batch.is_empty() && items.len() < count)
            {
                return Err(CHANGED.into());
            }
            items.extend(batch);
            if items.len() == count {
                return Ok(items);
            }
        }
        unreachable!()
    }

    async fn organization(&self, owner: &str, group: &str) -> Result<Review, String> {
        #[derive(Deserialize)]
        struct Organization {
            id: u64,
            login: String,
        }
        #[derive(Deserialize)]
        struct Policy {
            id: u64,
            name: String,
            visibility: String,
            inherited: bool,
            allows_public_repositories: bool,
        }
        let raw = self
            .api(&format!("orgs/{owner}"), false)
            .await
            .map_err(|_| ACCESS)?;
        let org: Organization = serde_json::from_slice(&raw).map_err(|_| ACCESS)?;
        if org.id == 0 || !org.login.eq_ignore_ascii_case(owner) {
            return Err(CHANGED.into());
        }
        let path = format!("orgs/{owner}/actions/runner-groups");
        let policies = self.pages::<Policy>(&path, "runner_groups").await?;
        let mut matches = policies
            .into_iter()
            .filter(|p| p.name.eq_ignore_ascii_case(group));
        let policy = matches.next().ok_or(ACCESS)?;
        if matches.next().is_some()
            || policy.id == 0
            || policy.visibility != "selected"
            || policy.inherited
            || policy.allows_public_repositories
        {
            return Err(POLICY.into());
        }
        let selected = self
            .pages::<Metadata>(
                &format!("{path}/{}/repositories", policy.id),
                "repositories",
            )
            .await?;
        if selected.is_empty() {
            return Err(
                "Select at least one trusted private repository in GitHub's runner group settings."
                    .into(),
            );
        }
        let mut repositories = Vec::with_capacity(selected.len());
        for repo in selected {
            if !repo
                .full_name
                .split_once('/')
                .is_some_and(|(o, _)| o.eq_ignore_ascii_case(owner))
            {
                return Err(CHANGED.into());
            }
            // An organization runner manager need not administer each repository.
            repositories.push(repo.checked(None)?);
        }
        repositories.sort_by_key(|r| r.name.to_ascii_lowercase());
        Ok(Review {
            group: Some(Group {
                id: policy.id,
                name: policy.name,
                owner: org.login,
                organization_id: org.id,
            }),
            repositories,
        })
    }

    pub(super) async fn review(&self, selection: &Selection) -> Result<Review, String> {
        let review = match selection {
            Selection::Repositories(names) => {
                let mut repositories = Vec::with_capacity(names.len());
                for batch in names.chunks(6) {
                    let mut checks = tokio::task::JoinSet::new();
                    for (index, name) in batch.iter().cloned().enumerate() {
                        let tools = self.clone();
                        checks.spawn(async move { (index, tools.inspect(&name).await) });
                    }
                    let mut checked = Vec::new();
                    while let Some(task) = checks.join_next().await {
                        let (index, r) = task.map_err(|_| SIGN_IN)?;
                        checked
                            .push((index, r.map_err(|err| format!("{} · {err}", batch[index]))?));
                    }
                    checked.sort_by_key(|(i, _)| *i);
                    repositories.extend(checked.into_iter().map(|(_, r)| r));
                }
                Review {
                    repositories,
                    group: None,
                }
            }
            Selection::Organization { owner, group } => {
                if Selection::parse(owner, Some(group))? != *selection {
                    return Err(ACCESS.into());
                }
                self.organization(owner, group).await?
            }
        };
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        if review.repositories.is_empty()
            || review
                .repositories
                .iter()
                .any(|r| !ids.insert(r.id) || !names.insert(r.name.to_ascii_lowercase()))
        {
            return Err("Select distinct private repositories.".into());
        }
        Ok(review)
    }

    pub(super) async fn check_repository_runners(
        &self,
        binding: Binding<'_>,
    ) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Member {
            id: u64,
            name: String,
        }
        let members = self
            .pages::<Member>(&binding.api(), "runners")
            .await
            .map_err(|_| SIGN_IN)?;
        if binding.slots.iter().any(|s| {
            !members
                .iter()
                .any(|m| m.id == s.runner_id && m.name == s.name())
        }) {
            return Err(format!(
                "A fixed runner was removed from {}. Reopen setup to register it again.",
                binding.name
            ));
        }
        Ok(())
    }

    pub(super) async fn check_membership(
        &self,
        group: &Group,
        slots: &[Identity],
    ) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Member {
            id: u64,
            name: String,
        }
        let path = format!(
            "orgs/{}/actions/runner-groups/{}/runners",
            group.owner, group.id
        );
        let members = self.pages::<Member>(&path, "runners").await?;
        if slots.iter().any(|s| {
            !members
                .iter()
                .any(|m| m.id == s.runner_id && m.name == s.name())
        }) {
            return Err("A fixed runner is missing from its approved GitHub runner group. Check Actions → Runner groups.".into());
        }
        Ok(())
    }
}

impl Review {
    pub(super) fn approved(&self) -> Vec<RepositoryRef> {
        self.repositories.iter().map(RepositoryRef::from).collect()
    }
}
