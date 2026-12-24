//! The repositories allowed to send jobs and the targets at which GitHub
//! registers listeners are different sets for organization runners.
use super::*;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryRef {
    pub id: u64,
    pub name: String,
}

impl From<&Repository> for RepositoryRef {
    fn from(r: &Repository) -> Self {
        Self {
            id: r.id,
            name: r.name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Additional {
    pub repository: RepositoryRef,
    pub slots: Vec<Identity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: u64,
    pub name: String,
    pub owner: String,
    pub organization_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sharing {
    Repositories {
        others: Vec<Additional>,
    },
    Organization {
        group: Group,
        repositories: Vec<RepositoryRef>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Repositories(Vec<String>),
    Organization { owner: String, group: String },
}

impl Selection {
    pub fn parse(input: &str, group: Option<&str>) -> Result<Self, String> {
        if let Some(group) = group {
            let owner = input.trim();
            let group = group.trim();
            if !valid_group(owner, group) {
                return Err(
                    "Enter the organization login and the name of an existing runner group.".into(),
                );
            }
            return Ok(Self::Organization {
                owner: owner.to_owned(),
                group: group.to_owned(),
            });
        }
        let mut seen = HashSet::new();
        let mut repos = Vec::new();
        for part in input.split([',', '\n']) {
            let name = repository(part)?;
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(format!("Duplicate repository: {name}"));
            }
            repos.push(name);
        }
        Ok(Self::Repositories(repos))
    }

    pub fn saved(g: &GithubConfig) -> Option<Self> {
        let saved = g.fixed.as_ref()?;
        Some(if let Some(group) = saved.group() {
            Self::Organization {
                owner: group.owner.clone(),
                group: group.name.clone(),
            }
        } else {
            Self::Repositories(
                repositories(g)
                    .into_iter()
                    .map(|(s, _)| s.to_owned())
                    .collect(),
            )
        })
    }

    pub fn matches(&self, g: &GithubConfig) -> bool {
        match (self, Self::saved(g)) {
            (Self::Repositories(a), Some(Self::Repositories(b))) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|name| b.iter().any(|n| name.eq_ignore_ascii_case(n)))
            }
            (
                Self::Organization { owner, group },
                Some(Self::Organization { owner: o, group: n }),
            ) => owner.eq_ignore_ascii_case(&o) && group.eq_ignore_ascii_case(&n),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub repositories: Vec<Repository>,
    pub group: Option<Group>,
}

impl Review {
    pub fn target(&self) -> &str {
        self.group
            .as_ref()
            .map(|g| g.owner.as_str())
            .or_else(|| self.repositories.first().map(|r| r.name.as_str()))
            .unwrap_or_default()
    }

    pub fn selection(&self) -> Selection {
        match &self.group {
            Some(g) => Selection::Organization {
                owner: g.owner.clone(),
                group: g.name.clone(),
            },
            None => {
                Selection::Repositories(self.repositories.iter().map(|r| r.name.clone()).collect())
            }
        }
    }

    pub fn matches(&self, g: &GithubConfig) -> bool {
        let Some(fixed) = &g.fixed else { return false };
        let expected = repositories(g);
        fixed.group() == self.group.as_ref()
            && self.repositories.len() == expected.len()
            && self
                .repositories
                .iter()
                .all(|r| expected.contains(&(r.name.as_str(), r.id)))
    }

    pub fn names(&self) -> String {
        self.repositories
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn registrations(&self, count: u32) -> usize {
        count as usize
            * if self.group.is_some() {
                1
            } else {
                self.repositories.len()
            }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Binding<'a> {
    pub name: &'a str,
    pub id: u64,
    pub slots: &'a [Identity],
    pub group: Option<&'a Group>,
}

impl Binding<'_> {
    pub fn scope(self) -> Scope {
        if self.group.is_some() {
            Scope::Org
        } else {
            Scope::Repo
        }
    }

    pub fn storage_id(self) -> String {
        match self.group {
            Some(g) => format!("org-{}-{}", self.id, g.id),
            None => self.id.to_string(),
        }
    }
}

pub fn bindings(g: &GithubConfig) -> Vec<Binding<'_>> {
    let Some(saved) = &g.fixed else {
        return Vec::new();
    };
    let mut result = vec![Binding {
        name: &g.target,
        id: saved.repository_id,
        slots: &saved.slots,
        group: saved.group(),
    }];
    if let Some(Sharing::Repositories { others }) = &saved.sharing {
        result.extend(others.iter().map(|other| Binding {
            name: &other.repository.name,
            id: other.repository.id,
            slots: &other.slots,
            group: None,
        }));
    }
    result
}

pub fn repositories(g: &GithubConfig) -> Vec<(&str, u64)> {
    match g.fixed.as_ref().and_then(|r| r.sharing.as_ref()) {
        Some(Sharing::Organization { repositories, .. }) => repositories
            .iter()
            .map(|r| (r.name.as_str(), r.id))
            .collect(),
        _ => bindings(g).into_iter().map(|b| (b.name, b.id)).collect(),
    }
}

fn valid_group(owner: &str, name: &str) -> bool {
    crate::config::is_github_login(owner)
        && !name.is_empty()
        && !name.starts_with('-')
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

impl Registrations {
    pub fn group(&self) -> Option<&Group> {
        if let Some(Sharing::Organization { group, .. }) = &self.sharing {
            Some(group)
        } else {
            None
        }
    }

    pub fn per_repository(&self) -> bool {
        matches!(self.sharing, Some(Sharing::Repositories { .. }))
    }

    pub(super) fn valid_sharing(&self) -> bool {
        match &self.sharing {
            None => true,
            Some(Sharing::Repositories { others }) => {
                let mut keys: HashSet<_> = self.slots.iter().map(|s| &s.key).collect();
                !others.is_empty()
                    && others.iter().all(|extra| {
                        extra.slots.len() == self.slots.len()
                            && valid_journal(&extra.slots)
                            && extra.slots.iter().all(|s| s.valid() && keys.insert(&s.key))
                    })
            }
            Some(Sharing::Organization {
                group,
                repositories,
            }) => {
                group.organization_id == self.repository_id
                    && group.id != 0
                    && valid_group(&group.owner, &group.name)
                    && !repositories.is_empty()
            }
        }
    }
}

pub(super) fn valid_targets(g: &GithubConfig) -> bool {
    let Some(fixed) = &g.fixed else { return false };
    match fixed.group() {
        Some(group) if g.scope != Scope::Org || g.target != group.owner => return false,
        None if g.scope != Scope::Repo => return false,
        _ => {}
    }
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    repositories(g).into_iter().all(|(name, id)| {
        id != 0
            && ids.insert(id)
            && names.insert(name.to_ascii_lowercase())
            && repository(name).as_deref() == Ok(name)
            && fixed.group().is_none_or(|group| {
                name.split_once('/')
                    .is_some_and(|(owner, _)| owner.eq_ignore_ascii_case(&group.owner))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_and_shared_bindings_round_trip_without_an_app_or_an_extra_job() {
        for cfg in [test_config(), test_shared(1, false), test_shared(8, true)] {
            let raw = cfg.to_toml().unwrap();
            let parsed = Config::parse(&raw).unwrap();
            assert_eq!(cfg, parsed);
            assert_eq!(cfg.route_yaml(), "runs-on: self-hosted");
            assert!(cfg.github.repositories.is_empty());
            let g = &cfg.github;
            let request = Selection::saved(g).unwrap();
            assert!(request.matches(g));
            if !g.fixed.as_ref().unwrap().per_repository() {
                assert_eq!(bindings(g).len(), 1);
            }
            assert_eq!(
                repositories(g).len(),
                if g.fixed.as_ref().unwrap().sharing.is_some() {
                    3
                } else {
                    1
                }
            );
        }
        assert!(!test_config().to_toml().unwrap().contains("sharing"));
        let g = test_shared(2, false).github;
        assert_eq!(bindings(&g).iter().map(|b| b.slots.len()).sum::<usize>(), 6);
        let request =
            Selection::parse("https://github.com/acme/api, Acme/Web, acme/mobile", None).unwrap();
        assert!(request.matches(&g));
        for name in [
            "acme/web,Acme/Web",
            "acme/web,",
            "acme/web,org",
            "--help",
            "../foo/a",
        ] {
            assert!(Selection::parse(name, None).is_err());
        }
        for (owner, name) in [
            ("acme/web", "a"),
            ("acme", "--bad"),
            ("acme", "x\ny"),
            ("acme", ""),
        ] {
            assert!(Selection::parse(owner, Some(name)).is_err());
        }
    }

    #[test]
    fn reject_mixed_scope_reused_credentials_and_unapproved_repository_ids() {
        let mut c = test_shared(2, false);
        let ids = c.github.fixed.as_mut().unwrap();
        let Some(Sharing::Repositories { others }) = &mut ids.sharing else {
            unreachable!()
        };
        others[0].slots[0].key.clone_from(&ids.slots[0].key);
        assert!(c.validate().is_err());
        for change in 0..4 {
            let mut c = test_shared(2, false);
            let Some(Sharing::Repositories { others }) =
                &mut c.github.fixed.as_mut().unwrap().sharing
            else {
                unreachable!()
            };
            match change {
                0 => others[0].repository.id = 11,
                1 => others[0].repository.name = "Acme/Web".into(),
                2 => others[0].slots.clear(),
                _ => others.clear(),
            }
            assert!(c.validate().is_err());
        }
        for change in 0..5 {
            let mut c = test_shared(2, true);
            let Some(Sharing::Organization {
                group,
                repositories,
            }) = &mut c.github.fixed.as_mut().unwrap().sharing
            else {
                unreachable!()
            };
            match change {
                0 => group.id = 0,
                1 => group.organization_id = 1,
                2 => repositories[0].name = "other/web".into(),
                3 => repositories.clear(),
                _ => c.github.scope = Scope::Repo,
            }
            assert!(c.validate().is_err());
        }
    }
}
