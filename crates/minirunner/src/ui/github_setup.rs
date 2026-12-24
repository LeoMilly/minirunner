use super::*;
use minirunner_core::app_setup::{numeric, Candidate, Key, Plan, Verified};
mod quick;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    New,
    Import,
    Saved,
}

pub(super) struct Setup {
    pub(super) quick: quick::Quick,
    organization: bool,
    source: Source,
    app: TextEdit,
    installation: TextEdit,
    pub automatic: bool,
    pub pool: bool,
    publish: bool,
    billing: bool,
    blacksmith: bool,
    pub review: Option<Review>,
}
impl Setup {
    pub(super) fn show_advanced(&mut self) {
        self.quick.enabled = false;
        self.quick.public = None;
    }

    pub fn from_config(c: &Config) -> Self {
        let g = &c.github;
        let saved =
            !g.app_id.is_empty() && g.auth_mode == minirunner_core::config::AuthMode::GithubApp;
        let quick = quick::Quick::new(c);
        Self {
            pool: c.router.free_pool.is_some(),
            quick,
            organization: g.app_organization.unwrap_or(true),
            source: if saved { Source::Saved } else { Source::New },
            app: TextEdit::new(g.app_id.clone()),
            installation: TextEdit::new(g.installation_id.clone()),
            automatic: c.router.github_auto,
            publish: c.router.publish_state,
            billing: saved && c.router.enabled && g.app_billing,
            blacksmith: c.router.blacksmith_enabled,
            review: None,
        }
    }
}
pub(super) struct Review {
    pub base: Config,
    pub plan: Plan,
    source: Source,
    ids: Option<(String, String)>,
    page: usize,
    candidate: Option<Candidate>,
    pub verified: Option<Verified>,
}
impl Review {
    fn new(s: &Ui) -> Result<Self, String> {
        let base = s
            .snapshot
            .as_ref()
            .ok_or("Wait for settings.")?
            .config
            .clone();
        if base.runners.os_mode != minirunner_core::config::OsMode::Linux {
            return Err("Repository pools require Linux worker mode.".into());
        }
        let f = &s.github;
        let plan = Plan {
            free_pool: (f.pool && !s.hybrid)
                .then(|| minirunner_core::config::FreePool::for_owner(f.organization)),
            github_auto: f.automatic && !s.hybrid,
            organization: f.organization,
            repositories: s
                .target
                .text
                .split(',')
                .map(|v| v.trim().to_owned())
                .collect(),
            hybrid: s.hybrid,
            publish: s.hybrid && f.publish,
            billing: s.hybrid && f.organization && f.billing,
            blacksmith: s.hybrid && f.organization && f.blacksmith,
        };
        plan.validate()?;
        let ids = match f.source {
            Source::New => None,
            Source::Import => Some((f.app.text.trim().into(), f.installation.text.trim().into())),
            Source::Saved => Some((
                base.github.app_id.clone(),
                base.github.installation_id.clone(),
            )),
        };
        if let Some((app, installation)) = &ids {
            numeric(app)?;
            numeric(installation)?;
        }
        Ok(Self {
            base,
            plan,
            source: f.source,
            ids,
            page: 0,
            candidate: None,
            verified: None,
        })
    }
}

pub fn ready(s: &Ui) -> bool {
    s.github.review.as_ref().is_some_and(|r| {
        r.verified.as_ref().is_some_and(|v| v.current(&r.plan))
            && s.snapshot
                .as_ref()
                .is_some_and(|snap| snap.config == r.base && snap.workers.is_empty())
    })
}

fn note(t: tok::Theme, value: impl Into<String>) -> El {
    text(value.into()).font(type_::LABEL).color(t.text).wrap()
}
fn flag(s: &Ui, label: &str, on: bool) -> String {
    format!(
        "{} · {}",
        label,
        if on {
            s.tr("on", "켬")
        } else {
            s.tr("off", "끔")
        }
    )
}

pub(super) fn can_connect(s: &Ui) -> bool {
    quick::can_connect(s)
}

pub(super) fn connect_button(s: &Ui, t: tok::Theme) -> El {
    quick::connect_button(s, t)
}

pub fn view(s: &Ui, t: tok::Theme) -> El {
    let f = &s.github;
    if let Some(r) = &f.review {
        return review(s, r, t);
    }
    if f.quick.enabled {
        return quick::view(s, t);
    }
    let mut tools = row().gap(8.).center_y();
    if prerequisites::uses_linux(s)
        && s.snapshot
            .as_ref()
            .is_some_and(|v| v.config.runners.os_mode == minirunner_core::config::OsMode::Linux)
    {
        tools = tools.child(subtle(
            "quick-mode",
            visual::BACK,
            s.tr("Quick setup", "새 간편 연결"),
            t,
            |u, _| {
                u.app_mode = true;
                u.pat = TextEdit::new("").secure();
                u.github.quick.enabled = true;
                u.github.quick.saved = false;
                u.hybrid = false;
                u.message.clear();
            },
        ));
    }
    tools = tools.child(row().grow(1.)).child(button(
        "hybrid",
        &flag(s, "Hybrid", s.hybrid),
        t,
        |u, _| u.hybrid = !u.hybrid,
    ));
    let mut modes = row().gap(8.);
    for (key, label, source) in [
        ("new-app", s.tr("New App", "새 앱"), Source::New),
        ("import", s.tr("Import App", "앱 가져오기"), Source::Import),
        ("saved", s.tr("Saved App", "저장된 앱"), Source::Saved),
    ] {
        if source == Source::Saved
            && !s
                .snapshot
                .as_ref()
                .is_some_and(|v| !v.config.github.app_id.is_empty())
        {
            continue;
        }
        modes = modes.child(button(
            key,
            &format!(
                "{}{}",
                if s.app_mode && f.source == source {
                    "✓ "
                } else {
                    ""
                },
                label
            ),
            t,
            move |u, _| {
                u.app_mode = true;
                u.github.source = source;
                u.message.clear()
            },
        ))
    }
    modes = modes.child(button(
        "pat-mode",
        if s.app_mode { "PAT" } else { "✓ PAT" },
        t,
        |u, _| {
            u.app_mode = false;
            u.message.clear();
        },
    ));
    let mut page = col().gap(16.).child(tools).child(modes);
    if !s.hybrid
        && s.snapshot
            .as_ref()
            .is_some_and(|v| v.config.runners.os_mode == minirunner_core::config::OsMode::Linux)
    {
        page = page.child(quick::automatic_choice(s, t));
    }
    if !s.app_mode {
        return page
            .child(note(
                t,
                s.tr(
                    "Repositories (owner/web, owner/api) or organization",
                    "저장소 목록 또는 조직",
                ),
            ))
            .child(field("target", &s.target, t, |u| &mut u.target))
            .child(note(
                t,
                s.tr(
                    "GitHub PAT · blank reuses saved PAT",
                    "GitHub PAT · 비우면 기존 PAT 사용",
                ),
            ))
            .child(field("pat", &s.pat, t, |u| &mut u.pat));
    }
    page = page
        .child(
            segments(t, s.tr("Owner type", "소유자 유형"))
                .child(segment(
                    "user-owner",
                    visual::USER,
                    s.tr("Personal", "개인"),
                    !f.organization,
                    t,
                    |u, _| u.github.organization = false,
                ))
                .child(segment(
                    "org-owner",
                    visual::ORG,
                    s.tr("Organization", "조직"),
                    f.organization,
                    t,
                    |u, _| u.github.organization = true,
                )),
        )
        .child(caption(
            t,
            s.tr(
                "Private repositories under the App owner, e.g. acme/web, acme/api",
                "앱 소유자 계정의 비공개 저장소 이름을 입력하세요. 예) acme/web, acme/api",
            ),
        ))
        .child(field("target", &s.target, t, |u| &mut u.target));
    if f.source == Source::Import {
        page = page
            .child(note(
                t,
                s.tr(
                    "App ID (General) and installation ID (installation settings URL)",
                    "앱 ID (일반) 및 설치 ID (설치 설정 URL)",
                ),
            ))
            .child(
                row()
                    .gap(10.)
                    .child(field("app-id", &f.app, t, |u| &mut u.github.app).grow(1.))
                    .child(
                        field("installation-id", &f.installation, t, |u| {
                            &mut u.github.installation
                        })
                        .grow(1.),
                    ),
            );
    }
    if s.hybrid {
        let mut features = row().gap(8.).child(button(
            "publish",
            &flag(s, s.tr("Publish state", "상태 게시"), f.publish),
            t,
            |u, _| u.github.publish = !u.github.publish,
        ));
        if f.organization {
            features = features.child(button(
                "bs",
                &flag(s, "Blacksmith", f.blacksmith),
                t,
                |u, _| u.github.blacksmith = !u.github.blacksmith,
            ));
            features = features.child(button(
                "billing",
                &flag(s, s.tr("Read org billing", "조직 사용량 읽기"), f.billing),
                t,
                |u, _| u.github.billing = !u.github.billing,
            ))
        }
        page = page.child(features)
    }
    page.child(button(
        "review-app",
        s.tr("Review scope and permissions", "범위 및 권한 검토"),
        t,
        |u, _| match Review::new(u) {
            Ok(r) => {
                u.github.review = Some(r);
                u.message.clear()
            }
            Err(e) => u.message = e,
        },
    ))
}

pub fn summary(s: &Ui, r: &Review, t: tok::Theme) -> El {
    let p = &r.plan;
    let owner = if p.organization {
        s.tr("Organization", "조직")
    } else {
        s.tr("Personal", "개인")
    };
    let public = r.verified.as_ref().is_some_and(Verified::public_app);
    let ids = if let Some(slug) = r.verified.as_ref().and_then(Verified::device_app) {
        format!("GitHub App  ·  {slug}")
    } else if let Some(v) = &r.verified {
        let (a, i) = v.ids();
        format!("App {a} / Installation {i}")
    } else if let Some((a, i)) = &r.ids {
        format!("App {a} / Installation {i}")
    } else if let Some(c) = &r.candidate {
        format!("App {}", c.app_id)
    } else {
        s.tr("New private App", "새 비공개 앱").into()
    };
    let mut grants = s
        .tr(
            "Repository Administration R/W · Actions read · Metadata read",
            "저장소 관리 읽기/쓰기 · Actions 및 메타데이터 읽기",
        )
        .to_string();
    if public || p.publish || p.github_auto || p.free_pool.is_some_and(|pool| pool.hosted()) {
        grants.push_str(s.tr(" · Variables R/W", " · 변수 읽기/쓰기"))
    }
    if p.billing || p.free_pool.is_some_and(|pool| pool.github) {
        grants.push_str(s.tr(" · Organization Administration read", " · 조직 관리 읽기"))
    }
    let summary = col()
        .gap(8.)
        .child(
            row()
                .center_y()
                .gap(9.)
                .child(icon(
                    if p.organization {
                        visual::ORG
                    } else {
                        visual::USER
                    },
                    18.,
                    t.indicator,
                ))
                .child(heading(t, p.owner()))
                .child(caption(t, owner)),
        )
        .child(caption(t, &ids))
        .child(visual::hint(t, visual::SHIELD, &grants));
    if let Some(pool) = p.free_pool {
        return summary.child(note(t, if pool.hosted() {
            s.tr("Self-hosted pool · one publisher per repository. Only enable trusted jobs. Verify $0 limits in both services.",
                "무료 러너 풀 · 저장소마다 Mac 한 대만 배정합니다. 신뢰하는 작업만 연결하고 두 서비스의 $0 차단을 확인하세요.")
        } else {
            s.tr("Self-hosted jobs can run on any matching runner. Personal accounts use local runners only.",
                "개인 계정은 로컬 러너만 사용합니다. self-hosted 라벨이 같은 다른 러너도 작업을 받을 수 있습니다.")
        }));
    }
    if p.github_auto {
        return summary.child(note(
            t,
            s.tr(
                "GitHub Auto · publish available slots · GitHub-hosted jobs can incur charges",
                "GitHub 자동 배정 · 여유 슬롯 게시 · GitHub 호스팅 비용이 발생할 수 있습니다",
            ),
        ));
    }
    if !p.hybrid {
        return summary;
    }
    summary.child(note(
        t,
        format!(
            "{}   /   {}   /   {}   /   {}",
            flag(s, "Hybrid", p.hybrid),
            flag(s, s.tr("Publish state", "상태 게시"), p.publish),
            flag(s, s.tr("Org billing", "조직 사용량"), p.billing),
            flag(s, "Blacksmith", p.blacksmith)
        ),
    ))
}
pub fn final_scope(s: &Ui, r: &Review, t: tok::Theme) -> El {
    let count = r.plan.repositories.len();
    let title = if let Some(app) = r.verified.as_ref().and_then(Verified::device_app) {
        if s.korean {
            format!("비공개 저장소 {count}개  ·  {app} 로그인 정보를 키체인에 저장합니다")
        } else {
            format!("{count} private repositories · Save your {app} sign-in in Keychain")
        }
    } else if s.korean {
        format!("비공개 저장소 {count}개  ·  저장소별 러너")
    } else {
        format!(
            "{count} private {}  ·  repository runners only",
            if count == 1 {
                "repository"
            } else {
                "repositories"
            }
        )
    };
    col()
        .gap(8.)
        .child(visual::rule(t))
        .child(caption(t, &title))
        .child(
            text(r.plan.repositories.join("   ·   "))
                .font(TextStyle::new(14., 560.))
                .color(t.text)
                .wrap_anywhere(),
        )
}

fn review(s: &Ui, r: &Review, t: tok::Theme) -> El {
    let mut page = col().gap(9.).child(summary(s, r, t));
    for repo in r.plan.repositories.iter().skip(r.page * 3).take(3) {
        page = page.child(note(t, repo.clone()))
    }
    if r.plan.hybrid {
        page=page.child(note(t,s.tr("External workflows may incur charges. No workflows or provider settings are changed here.","외부 워크플로는 과금될 수 있습니다. 워크플로와 제공자 설정은 변경하지 않습니다.")))
    }
    if s.busy {
        return page;
    }
    let mut actions = row().gap(8.).child(button(
        "edit-app",
        s.tr("Edit connection", "연결 정보 편집"),
        t,
        |u, _| {
            u.github.review = None;
            u.message.clear()
        },
    ));
    if r.page > 0 {
        actions = actions.child(button(
            "previous-repos",
            s.tr("Previous", "이전 목록"),
            t,
            |u, _| u.github.review.as_mut().unwrap().page -= 1,
        ))
    }
    if (r.page + 1) * 3 < r.plan.repositories.len() {
        return page.child(actions.child(button(
            "more-repos",
            s.tr("More repositories", "다음 저장소"),
            t,
            |u, _| u.github.review.as_mut().unwrap().page += 1,
        )));
    }
    if s.snapshot
        .as_ref()
        .is_none_or(|snap| snap.config != r.base || !snap.workers.is_empty())
    {
        return page
            .child(note(
                t,
                s.tr(
                    "Workers active or settings changed. Drain and review again.",
                    "워커 실행 중이거나 설정이 변경되었습니다. 워커 종료 후 다시 검토하세요.",
                ),
            ))
            .child(actions);
    }
    if ready(s) {
        page = page.child(note(
            t,
            s.tr(
                "Verified for five minutes. Next reviews capacity. Nothing saved yet.",
                "5분간 확인 유효. 다음 단계에서 용량을 검토합니다. 아직 저장하지 않았습니다.",
            ),
        ));
    } else if r.candidate.is_some() || r.verified.is_some() {
        page=page.child(note(t,s.tr("Check the App’s current permissions and selected repositories before enabling runners.", "러너를 켜기 전에 앱 권한과 선택한 저장소를 다시 확인합니다.")));
        actions = actions.child(button(
            "verify-app",
            s.tr("Verify with GitHub", "GitHub에서 확인"),
            t,
            verify,
        ));
    } else {
        let (description,label)=match r.source{
            Source::New=>(s.tr("GitHub will ask you to create and install a private App. Choose Only select repositories and exactly this list. No events, webhooks or user OAuth. A temporary local callback receives the key.","GitHub에서 비공개 앱 생성 및 설치를 승인하고 위 저장소만 선택하세요. 이벤트, 웹훅, 사용자 OAuth 없이 임시 로컬 콜백으로 키를 받습니다."),s.tr("Open GitHub to create and install","GitHub에서 생성 및 설치")),
            Source::Import=>(s.tr("Use a dedicated App with these exact grants and only these repositories. Choose its RSA PEM locally. The original file stays in place.","위 권한과 저장소만 지정한 전용 앱의 RSA PEM 파일을 선택하세요. 원본은 유지됩니다."),s.tr("Choose local PEM…","로컬 PEM 선택…")),
            Source::Saved=>(s.tr("Read the saved App credentials from Keychain for verification.","확인을 위해 키체인에서 앱 인증 정보를 읽습니다."),s.tr("Use saved credentials","저장한 인증 정보 사용")),
        };
        page = page.child(note(t, description));
        actions = actions.child(button("load-key", label, t, load_key));
    }
    page.child(actions)
}

fn choose(korean: bool) -> Result<Key, String> {
    let script = if korean {
        r#"POSIX path of (choose file with prompt "GitHub 앱 RSA PEM 선택")"#
    } else {
        r#"POSIX path of (choose file with prompt "Choose the GitHub App RSA PEM")"#
    };
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .map_err(|_| "Cannot open file picker.")?;
    if !out.status.success() {
        return Err("No key selected.".into());
    }
    let path = std::str::from_utf8(&out.stdout)
        .ok()
        .and_then(|v| v.strip_suffix('\n'))
        .filter(|v| v.starts_with('/'))
        .ok_or("Invalid selection.")?;
    Key::read(std::path::Path::new(path))
}
fn load_key(u: &mut Ui, _: &mut Tx) {
    if u.busy {
        return;
    }
    let (Some(r), Some(handle)) = (&u.github.review, u.handle.clone()) else {
        return;
    };
    let (plan, ids, source, base) = (r.plan.clone(), r.ids.clone(), r.source, r.base.clone());
    let host = Arc::clone(&u.host);
    let ko = u.korean;
    u.busy = true;
    u.message = u
        .tr("Waiting for your selection…", "선택을 기다리는 중…")
        .into();
    std::thread::spawn(move || {
        let result = if let Some((app_id, installation_id)) = ids {
            let key = if source == Source::Saved {
                host.saved_key(&base)
            } else {
                choose(ko)
            };
            key.map(|key| Candidate {
                app_id,
                installation_id: Some(installation_id),
                key,
            })
        } else {
            minirunner_core::manifest::login(&plan)
        };
        handle.update(move |u, _| {
            u.busy = false;
            match result {
                Ok(c) => {
                    if let Some(r) = &mut u.github.review {
                        r.candidate = Some(c)
                    }
                    u.message.clear()
                }
                Err(e) => u.message = e,
            }
        });
    });
}
fn verify(u: &mut Ui, _: &mut Tx) {
    if u.busy {
        return;
    }
    let (Some(r), Some(handle)) = (&mut u.github.review, u.handle.clone()) else {
        return;
    };
    let Some(c) = r
        .candidate
        .take()
        .or_else(|| r.verified.take().map(Verified::into_candidate))
    else {
        return;
    };
    let plan = r.plan.clone();
    u.busy = true;
    u.message = u
        .tr("Checking GitHub access…", "GitHub 접근 권한 확인 중…")
        .into();
    std::thread::spawn(move || {
        let result = c.verify(plan);
        handle.update(move |u, _| {
            u.busy = false;
            let Some(r) = &mut u.github.review else {
                return;
            };
            match result {
                Ok(v) => {
                    r.verified = Some(v);
                    u.message.clear()
                }
                Err((c, e)) => {
                    r.candidate = Some(c);
                    u.message = e
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_is_local_and_never_enables_an_unverified_import() {
        let mut u = preview::demo();
        u.snapshot.as_mut().unwrap().workers.clear();
        u.github.source = Source::Import;
        assert!(Review::new(&u).is_err());
        u.github.app = TextEdit::new("123");
        u.github.installation = TextEdit::new("456");
        u.github.billing = true;
        u.github.publish = true;
        u.github.blacksmith = true;
        u.hybrid = false;
        let r = Review::new(&u).unwrap();
        assert!(!r.plan.publish && !r.plan.billing && !r.plan.blacksmith);
        assert_eq!(r.plan.owner(), "acme");
        assert_eq!(r.plan.repositories.len(), 2);
        assert!(r.candidate.is_none() && r.verified.is_none());
        let previous = r.base.clone();
        u.github.review = Some(r);
        assert!(!ready(&u));
        finish_setup(&mut u);
        assert_eq!(previous, u.snapshot.as_ref().unwrap().config);
        assert!(std::sync::LazyLock::get(&u.host).is_none());
        u.github.review = None;
        u.hybrid = true;
        let r = Review::new(&u).unwrap();
        assert!(r.plan.publish && r.plan.billing && r.plan.blacksmith);
        u.github.organization = false;
        let personal = Review::new(&u).unwrap().plan;
        assert!(!personal.billing && !personal.blacksmith);
        u.target = TextEdit::new("one/web,two/app");
        assert!(Review::new(&u).is_err());
    }
}
