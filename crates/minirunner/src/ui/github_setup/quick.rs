//! Select repositories once in GitHub's installation screen. Keep the private
//! key in memory across retries, and require the final local review to save it.
use super::*;
use minirunner_core::app_setup::{device, Owner, Registration};
mod public;
mod shared;
use std::sync::atomic::{AtomicBool, Ordering};

/// Preserve private setup choices while exploring a team or publisher's App.
struct Draft {
    organization: bool,
    login: String,
    pool: bool,
    automatic: bool,
}

pub(in crate::ui) struct Quick {
    pub enabled: bool,
    pub saved: bool,
    organization: bool,
    login: TextEdit,
    alternatives: Option<Draft>,
    pub(in crate::ui) shared: bool,
    pub(super) public: Option<public::State>,
    profile: TextEdit,
    code: Option<String>,
    retry: Option<(Registration, Candidate)>,
    installation: Option<minirunner_core::manifest::PendingInstallation>,
    rechecking: bool,
    cancel: Option<Arc<AtomicBool>>,
}

impl Quick {
    pub(in crate::ui) fn can_switch(&self) -> bool {
        self.public.is_none()
            && !self.shared
            && self.alternatives.is_none()
            && self.retry.is_none()
            && self.installation.is_none()
    }

    #[cfg(any(debug_assertions, test))]
    pub(in crate::ui) fn demo_organization(&mut self) {
        self.public = None;
        self.organization = true;
        self.login = TextEdit::new("acme");
    }

    #[cfg(any(debug_assertions, test))]
    pub(in crate::ui) fn demo_shared(&mut self, code: bool) {
        self.demo_organization();
        self.shared = true;
        self.profile = TextEdit::new("https://github.com/apps/acme-ci");
        self.code = code.then(|| "ACME-ABCD".to_owned());
    }

    #[cfg(any(debug_assertions, test))]
    pub(in crate::ui) fn demo_installation(&mut self) {
        self.installation = Some(
            minirunner_core::manifest::PendingInstallation::for_app("minirunner-example").unwrap(),
        );
        self.cancel = Some(Arc::new(AtomicBool::new(false)));
    }

    pub fn new(c: &Config) -> Self {
        let first = !c.onboarding_completed && c.github.app_id.is_empty();
        let saved = c.onboarding_completed
            && !c.router.enabled
            && c.github.app_organization.is_some()
            && numeric(&c.github.app_id).is_ok()
            && numeric(&c.github.installation_id).is_ok()
            && !c.github.repositories.is_empty();
        let owner = c.github.target.split_once('/').map_or("", |(name, _)| name);
        let profile = c.github.device_app.as_deref().unwrap_or("");
        Self {
            saved,
            enabled: (saved || first)
                && c.github.auth_mode == minirunner_core::config::AuthMode::GithubApp
                && c.runners.os_mode == minirunner_core::config::OsMode::Linux,
            // A publisher can supply a shortcut, never select the owner on the user's behalf.
            organization: c.github.app_organization.unwrap_or(false),
            login: TextEdit::new(owner),
            alternatives: None,
            shared: false,
            public: None,
            profile: TextEdit::new(profile),
            code: None,
            retry: None,
            installation: None,
            rechecking: false,
            cancel: None,
        }
    }
}

pub(super) fn view(s: &Ui, t: tok::Theme) -> El {
    let quick = &s.github.quick;
    if let Some(state) = &quick.public {
        return public::view(s, t, state);
    }
    if s.busy && quick.shared && !quick.rechecking {
        return shared::challenge(s, t);
    }
    if s.busy && (quick.saved || quick.rechecking) {
        return panel(t).child(heading(
            t,
            s.tr(
                "Checking GitHub App permissions…",
                "GitHub 앱 권한을 확인하고 있습니다…",
            ),
        ));
    }
    if s.busy {
        return waiting_for_github(s, t);
    }
    if quick.retry.is_some() {
        let instructions = if quick.shared {
            s.tr(
                "Review the selected private repositories and your admin access, then try again.",
                "선택한 비공개 저장소와 관리 권한을 확인한 후 다시 시도하세요.",
            )
        } else {
            s.tr(
            "Select only active private repositories in GitHub, then retry here. The key is still in memory. Starting over discards it.",
            "GitHub에서 사용 중인 비공개 저장소만 선택하고 다시 확인하세요. 임시 키는 이 창에만 보관되며 처음부터 다시 하면 삭제됩니다.",
        )
        };
        let mut actions = row()
            .gap(10.)
            .child(primary("retry", s.tr("Check again", "다시 확인"), connect))
            .child(button(
                "discard",
                s.tr("Start over", "처음부터 다시 시작"),
                t,
                |u, _| {
                    u.github.quick.retry = None;
                    u.github.quick.installation = None;
                    u.message.clear();
                },
            ));
        if quick.installation.is_some() {
            actions = actions.child(reopen_installation(s, t));
        }
        return panel(t)
            .child(heading(
                t,
                s.tr("Check the App installation", "앱 설치를 확인하세요"),
            ))
            .child(caption(t, instructions))
            .child(actions);
    }
    if quick.shared {
        return shared::form(s, t);
    }
    if quick.saved {
        return saved_view(s, t);
    }
    if quick.alternatives.is_some() {
        return alternatives(s, t);
    }
    let title = s.tr(
        "Who will own the private GitHub App?",
        "비공개 GitHub 앱을 어디에 만들까요?",
    );
    let mut account = col().gap(10.).child(heading(t, title)).child(
        segments(t, title)
            .child(segment(
                "personal",
                visual::USER,
                s.tr("Personal", "개인"),
                !quick.organization,
                t,
                |u, _| {
                    u.github.quick.organization = false;
                    u.message.clear()
                },
            ))
            .child(segment(
                "organization",
                visual::ORG,
                s.tr("Organization", "조직"),
                quick.organization,
                t,
                |u, _| {
                    u.github.quick.organization = true;
                    u.message.clear()
                },
            )),
    );
    if quick.organization {
        account = account
            .child(caption(
                t,
                s.tr(
                    "Organization name or URL, e.g. acme or https://github.com/acme",
                    "조직 이름이나 주소를 입력하세요. 예) acme, https://github.com/acme",
                ),
            ))
            .child(field("organization-login", &quick.login, t, |u| {
                &mut u.github.quick.login
            }));
    }
    let access = s.tr(
        "Choose trusted private repositories on GitHub. Runner registration requires Administration read/write, plus Actions and Metadata read.",
        "신뢰하는 비공개 저장소만 선택하세요. 러너 등록에 저장소 관리 읽기·쓰기와 Actions 및 메타데이터 읽기가 필요합니다.",
    );
    let ownership = if quick.organization {
        s.tr(
            "Your organization owns the App. Its private key stays in this Mac’s Keychain.",
            "조직이 앱을 소유합니다. 개인 키는 이 Mac의 키체인에 저장합니다.",
        )
    } else {
        s.tr(
            "You own the App. Its private key stays in this Mac’s Keychain.",
            "내 계정이 앱을 소유합니다. 개인 키는 이 Mac의 키체인에 저장합니다.",
        )
    };
    col()
        .gap(14.)
        .child(account)
        .child(automatic_choice(s, t))
        .child(
            panel(t)
                .py(12.)
                .gap(6.)
                .child(visual::hint(t, visual::SHIELD, ownership))
                .child(caption(t, access)),
        )
}

fn reopen_installation(s: &Ui, t: tok::Theme) -> El {
    subtle(
        "reopen-installation",
        visual::OPEN,
        s.tr("Open installation", "설치 화면 열기"),
        t,
        |u, tx| {
            if let Some(installation) = &u.github.quick.installation {
                if tx.open_url_redacted(installation.url()).is_err() {
                    u.message = installation.url().to_owned();
                }
            }
        },
    )
}

fn waiting_for_github(s: &Ui, t: tok::Theme) -> El {
    let mut view = panel(t).gap(13.);
    if s.github.quick.installation.is_some() {
        view = view
            .child(heading(t,s.tr("Choose repositories on GitHub", "GitHub에서 저장소 선택")))
            .child(caption(t,s.tr("Select Only select repositories, choose trusted private repositories and click Install. If this window doesn't update, check the installation here.",
                "Only select repositories에서 신뢰하는 비공개 저장소만 고른 뒤 Install을 누르세요. 이 창이 그대로라면 아래에서 설치를 확인하세요.")))
            .child(row().center_y().gap(12.)
                .child(primary("check-installation",s.tr("Check installation", "설치 확인"), |u, _| {
                    if let Some(pending) = &u.github.quick.installation {
                        pending.check_now();
                        u.github.quick.rechecking = true;
                        u.message.clear();
                    }
                }))
                .child(reopen_installation(s,t)));
    } else {
        view = view
            .child(heading(t, s.tr("Create your private App on GitHub", "GitHub에서 비공개 앱 만들기")))
            .child(caption(t, s.tr("Confirm the account and App name on GitHub and approve creation. You’ll choose repositories next. No IDs or keys to copy.",
                "GitHub에서 내 계정 또는 조직과 앱 이름을 확인하고 생성을 승인하세요. 다음 화면에서 저장소를 고릅니다. ID나 키는 복사할 필요가 없습니다.")));
    }
    view.child(visual::rule(t))
        .child(caption(t,s.tr("Stopping here leaves any changes on GitHub in place. No key has been saved on this Mac.",
            "여기서 취소해도 GitHub에서 만든 앱과 승인 내역은 남습니다. 이 Mac에는 아직 키를 저장하지 않았습니다.")))
        .child(row().child(button(
            "cancel-registration",
            s.tr("Stop waiting", "기다리기 취소"),
            t,
            |u, _| {
                if let Some(cancel) = u.github.quick.cancel.take() {
                    cancel.store(true, Ordering::Relaxed);
                    u.github.quick.installation = None;
                    u.busy = false;
                    u.message.clear();
                }
            },
        )))
}

fn show_alternatives(u: &mut Ui, _: &mut Tx) {
    let q = &mut u.github.quick;
    q.alternatives = Some(Draft {
        organization: q.organization,
        login: q.login.text.clone(),
        pool: u.github.pool,
        automatic: u.github.automatic,
    });
    u.message.clear();
}

fn leave_alternatives(u: &mut Ui, _: &mut Tx) {
    let q = &mut u.github.quick;
    q.public = None;
    q.shared = false;
    if let Some(draft) = q.alternatives.take() {
        q.organization = draft.organization;
        q.login = TextEdit::new(draft.login);
        u.github.pool = draft.pool;
        u.github.automatic = draft.automatic;
    }
    if !q.saved {
        q.profile = TextEdit::new("");
    }
    prerequisites::suggest_limits(u);
    u.message.clear();
}

fn alternatives(s: &Ui, t: tok::Theme) -> El {
    let team = s.tr("Use a team App", "팀에서 등록한 앱 사용");
    let shared = s.tr("Use a public App link", "공개 앱 링크로 연결");
    col().gap(14.)
        .child(heading(t, s.tr("Other ways to connect", "다른 연결 방법")))
        .child(panel(t).gap(6.)
            .child(row().child(subtle("shared-app", visual::ORG, team, t, select_shared)))
            .child(caption(t, s.tr("Sign in to an existing App owned by you or your organization.",
                "내 계정이나 조직이 등록한 기존 앱에 로그인합니다."))))
        .child(panel(t).gap(6.)
            .child(row().child(subtle("public-app", visual::GLOBE, shared, t, public::enter)))
            .child(caption(t, s.tr("Only use a publisher you trust. The publisher can manage runners for every repository granted to this App on GitHub.",
                "공개 앱 운영자는 GitHub에서 허용한 모든 저장소의 러너를 관리할 수 있습니다. 신뢰하는 운영자의 앱만 선택하세요."))))
        .child(row().child(subtle(
            "advanced-setup", visual::TOOLS,
            s.tr("PEM, PAT or advanced setup", "PEM · PAT · 고급 설정"), t,
            |u, tx| {
                leave_alternatives(u, tx);
                u.github.show_advanced();
            },
        )))
}

fn settings_url(config: &Config, installation: bool) -> Option<String> {
    let g = &config.github;
    let (owner, _) = g.target.split_once('/')?;
    if minirunner_core::config::github_target_error(Scope::Org, owner).is_some() {
        return None;
    }
    let prefix = if g.app_organization? {
        format!("organizations/{owner}/")
    } else {
        String::new()
    };
    let page = if installation {
        format!("installations/{}", numeric(&g.installation_id).ok()?)
    } else {
        "apps".to_owned()
    };
    Some(format!("https://github.com/{prefix}settings/{page}"))
}

fn open_settings(u: &mut Ui, tx: &mut Tx, installation: bool) {
    let url = u
        .snapshot
        .as_ref()
        .and_then(|snap| settings_url(&snap.config, installation));
    if url.is_none_or(|url| tx.open_url_redacted(&url).is_err()) {
        u.message = u
            .tr(
                "Open GitHub App settings for the repository owner.",
                "저장소 소유자의 GitHub 앱 설정을 열어 주세요.",
            )
            .into();
    }
}

fn saved_view(s: &Ui, t: tok::Theme) -> El {
    let Some(snap) = &s.snapshot else {
        return col();
    };
    let g = &snap.config.github;
    let owner = s.github.quick.login.text.trim();
    let instructions = if g.device_public {
        s.tr("Check your current selection, or sign in again to choose a different account or repositories.",
            "연결한 저장소를 확인하거나 다시 로그인해 계정과 저장소를 변경할 수 있습니다.")
    } else {
        s.tr(
            "Change repository access on GitHub, then check the selection here. You can review the full list before saving.",
            "GitHub에서 저장소 선택을 변경한 뒤 이곳에서 다시 확인하세요. 저장하기 전에 전체 목록을 검토할 수 있습니다.",
        )
    };
    let saved = panel(t)
        .child(heading(
            t,
            &format!("{owner}  ·  GitHub App  #{}", g.app_id),
        ))
        .child(caption(t, instructions))
        .child(row().child(subtle(
            "installation",
            visual::OPEN,
            s.tr("Manage repositories", "GitHub에서 저장소 관리"),
            t,
            |u, tx| open_settings(u, tx, true),
        )));
    if g.device_app.is_some() {
        let hint = s.tr(
            "Switching creates a new private App. After connecting, remove the old App on GitHub if you no longer need it. Other users may still rely on it.",
            "전환하면 새 비공개 앱이 만들어집니다. 이전 앱은 GitHub에서 따로 해제해야 합니다. 다른 사용자도 쓰는지 먼저 확인하세요."
        );
        let again = button(
            "device-again",
            s.tr("Sign in again", "다시 로그인"),
            t,
            select_shared,
        );
        return col()
            .gap(16.)
            .child(saved)
            .child(visual::hint(t, visual::SHIELD, hint))
            .child(row().gap(10.).child(again).child(button(
                "own-app",
                s.tr("Switch to your own private App", "내 비공개 앱으로 전환"),
                t,
                |u, _| {
                    u.github.quick.saved = false;
                    u.github.quick.profile = TextEdit::new("");
                    u.message.clear();
                },
            )))
            .child(row().child(subtle(
                "advanced-setup",
                visual::TOOLS,
                s.tr("Advanced setup", "고급 설정"),
                t,
                |u, _| u.github.show_advanced(),
            )));
    }
    let mut view = col().gap(18.).child(saved).child(automatic_choice(s, t));
    if s.github.automatic != snap.config.router.github_auto
        || (s.github.quick.organization && s.github.pool != snap.config.router.free_pool.is_some())
    {
        let permissions = if s.github.pool && s.github.quick.organization {
            s.tr("Set repository Variables to Read and write and organization Administration to Read-only. Approve the change for the installation.",
                "저장소 Variables를 Read and write, 조직 Administration을 Read-only로 변경하고 설치된 앱의 권한을 승인하세요.")
        } else if snap
            .config
            .router
            .free_pool
            .is_some_and(|pool| pool.hosted())
        {
            if s.github.automatic {
                s.tr("Pause, confirm MINIRUNNER is self-hosted, then remove organization Administration access. Keep Variables read/write.",
                "일시정지 후 MINIRUNNER가 self-hosted인지 확인하고 조직 관리 권한만 제거하세요. Variables 읽기·쓰기는 유지하세요.")
            } else {
                s.tr("Restore local workflows first. Remove Variables and organization Administration access, then approve the change.",
                    "워크플로를 로컬 라벨로 되돌린 뒤 Variables와 조직 관리 권한을 제거하고 승인하세요.")
            }
        } else if s.github.automatic {
            s.tr("In GitHub App settings, set Variables to Read and write, then approve the new permissions for the installation.",
                "GitHub 앱 설정에서 Variables를 Read and write로 변경한 뒤 설치된 앱의 새 권한을 승인하세요.")
        } else {
            s.tr("Change existing Auto workflows to the local label first. Without updates, they will use hosted runners. Then remove the App’s Variables permission.",
                "기존 자동 배정 워크플로부터 로컬 라벨로 변경하세요. 게시가 끊기면 호스팅 러너를 사용합니다. 그다음 앱의 Variables 권한을 제거하세요.")
        };
        view = view
            .child(visual::hint(t, visual::ALERT, permissions))
            .child(row().child(subtle(
                "github-app-settings",
                visual::OPEN,
                s.tr("Open GitHub Apps", "GitHub 앱 설정 열기"),
                t,
                |u, tx| open_settings(u, tx, false),
            )));
    }
    view.child(row().child(subtle(
        "advanced-setup",
        visual::TOOLS,
        s.tr("Other connection options", "다른 연결 방법"),
        t,
        |u, _| u.github.show_advanced(),
    )))
}

pub(super) fn can_connect(s: &Ui) -> bool {
    s.github.quick.enabled && s.github.review.is_none() && s.github.quick.retry.is_none() && !s.busy
}

fn select_shared(u: &mut Ui, tx: &mut Tx) {
    if u.github.quick.saved
        && u.snapshot
            .as_ref()
            .is_some_and(|v| v.config.github.device_public)
    {
        public::enter(u, tx);
        return;
    }
    if !u.github.quick.saved {
        if let Some((owner, profile)) = device::preset() {
            u.github.quick.organization = true;
            u.github.quick.login = TextEdit::new(owner);
            u.github.quick.profile = TextEdit::new(profile);
            u.github.pool = true;
            u.github.automatic = false;
            prerequisites::suggest_limits(u);
        }
    }
    u.github.quick.shared = true;
    u.message.clear();
}

pub(super) fn connect_button(s: &Ui, t: tok::Theme) -> El {
    if let Some(state) = &s.github.quick.public {
        return public::action(s, t, state);
    }
    if s.github.quick.shared {
        return primary(
            "login-device",
            s.tr("Sign in with GitHub", "GitHub로 로그인"),
            connect,
        );
    }
    if s.github.quick.saved {
        return primary(
            "reconnect",
            s.tr("Check access", "선택한 저장소 확인"),
            connect,
        );
    }
    if s.github.quick.alternatives.is_some() {
        return button(
            "back-private",
            s.tr("Back to private App", "비공개 앱으로 돌아가기"),
            t,
            leave_alternatives,
        );
    }
    row()
        .gap(12.)
        .center_y()
        .child(subtle(
            "other-options",
            visual::TOOLS,
            s.tr("Existing App or advanced setup", "기존 앱 · 고급 설정"),
            t,
            show_alternatives,
        ))
        .child(primary(
            "connect-github",
            s.tr("Connect GitHub", "GitHub 연결하기"),
            connect,
        ))
}

pub(super) fn automatic_choice(s: &Ui, t: tok::Theme) -> El {
    let organization = if s.github.quick.enabled {
        s.github.quick.organization
    } else {
        s.github.organization
    };
    let detail = if s.github.pool && organization && s.app_mode {
        s.tr("Use the Mac first, then GitHub and Blacksmith with $0 blocking limits. Requires Variables read/write and organization Administration read.",
            "Mac을 먼저 쓰고, $0 초과 사용이 차단된 GitHub와 Blacksmith를 사용합니다. Variables 읽기·쓰기와 조직 관리 읽기가 필요합니다.")
    } else if s.github.pool {
        s.tr("Accept self-hosted jobs locally. Free hosted runners require a verified organization App.",
            "self-hosted 작업을 로컬에서 받습니다. GitHub와 Blacksmith의 무료분은 조직 앱에서만 확인할 수 있습니다.")
    } else if s.github.automatic {
        s.tr("Requires Variables read/write. With the Auto workflow, GitHub runs overflow jobs when this Mac is busy or offline. The check and hosted jobs can cost money.",
            "Variables 읽기·쓰기 권한이 필요합니다. 자동 배정 워크플로는 Mac이 바쁘거나 꺼져 있으면 GitHub에서 실행합니다. 배정과 빌드에 요금이 발생할 수 있습니다.")
    } else {
        s.tr(
            "Jobs wait when this Mac is busy or offline. No access to Actions variables is needed.",
            "Mac이 바쁘거나 꺼져 있으면 작업이 대기합니다. Actions 변수 권한은 필요 없습니다.",
        )
    };
    let title = s.tr("Routing policy", "작업 배정 정책");
    col()
        .gap(10.)
        .child(heading(t, title))
        .child(
            segments(t, title)
                .child(segment(
                    "only-mac",
                    visual::MAC,
                    s.tr("This Mac only", "이 Mac만"),
                    !s.github.automatic && !s.github.pool,
                    t,
                    |u, _| {
                        u.github.automatic = false;
                        u.github.pool = false;
                        prerequisites::suggest_limits(u);
                    },
                ))
                .child(segment(
                    "free-pool",
                    visual::LAYERS,
                    s.tr("Free pool", "무료 러너 풀"),
                    s.github.pool,
                    t,
                    |u, _| {
                        u.github.automatic = false;
                        u.github.pool = true;
                        prerequisites::suggest_limits(u);
                    },
                ))
                .child(segment(
                    "auto-github",
                    visual::ROUTE,
                    s.tr("GitHub Auto", "GitHub 자동 배정"),
                    s.github.automatic,
                    t,
                    |u, _| {
                        u.github.automatic = true;
                        u.github.pool = false;
                        prerequisites::suggest_limits(u);
                    },
                )),
        )
        .child(caption(t, detail))
}

fn connect(u: &mut Ui, _: &mut Tx) {
    if u.busy || u.step != 2 {
        return;
    }
    let (Some(snapshot), Some(handle)) = (&u.snapshot, u.handle.clone()) else {
        return;
    };
    if !snapshot.workers.is_empty() {
        u.message = u
            .tr(
                "Pause and wait for active jobs to finish.",
                "일시정지 후 작업이 끝날 때까지 기다려 주세요.",
            )
            .into();
        return;
    }
    let base = snapshot.config.clone();
    let host = Arc::clone(&u.host);
    let quick = &mut u.github.quick;
    let saved = quick.saved && !quick.shared;
    let app = if quick.shared {
        match device::App::parse(&quick.profile.text) {
            Ok(app) => Some(app),
            Err(_) => {
                u.message = u
                    .tr(
                        "Enter a GitHub App name or its github.com/apps/ link.",
                        "GitHub 앱 이름이나 github.com/apps/ 주소를 입력하세요.",
                    )
                    .into();
                return;
            }
        }
    } else {
        None
    };
    let (registration, candidate) = if let Some((reg, key)) = quick.retry.take() {
        (reg, Some(key))
    } else {
        let owner = if quick.organization {
            let Ok(owner) = Owner::organization(&quick.login.text) else {
                u.message = u
                    .tr(
                        "Enter the organization login, for example acme.",
                        "조직 계정 이름을 입력하세요. 예) acme",
                    )
                    .into();
                return;
            };
            owner
        } else {
            Owner::Personal
        };
        (
            Registration {
                free_pool: u
                    .github
                    .pool
                    .then(|| minirunner_core::config::FreePool::for_owner(quick.organization)),
                owner,
                github_auto: u.github.automatic,
            },
            None,
        )
    };
    let cancel = Arc::new(AtomicBool::new(false));
    quick.rechecking = candidate.is_some();
    quick.cancel = Some(Arc::clone(&cancel));
    u.busy = true;
    u.message.clear();
    std::thread::spawn(move || {
        let mut app = app;
        if candidate.is_none() && app.is_some() && base.github.device_app.is_some() {
            if let (Some(app), Ok(key)) = (app.as_mut(), host.device_key(&base)) {
                app.reuse_public_id(&key, &base.github);
            }
        }
        let key = match (candidate, app) {
            (Some(key), _) => Ok(key),
            (None, Some(app)) => device::login(&app, &registration, &cancel, |code| {
                let cancel = Arc::clone(&cancel);
                handle.update(move |u, _| {
                    if !cancel.load(Ordering::Relaxed) {
                        u.github.quick.code = Some(code);
                    }
                });
            }),
            (None, None) if saved => host.saved_key(&base).map(|key| Candidate {
                app_id: base.github.app_id.clone(),
                installation_id: Some(base.github.installation_id.clone()),
                key,
            }),
            (None, None) => minirunner_core::manifest::connect_with_progress(
                &registration,
                &cancel,
                |installation| {
                    let cancel = Arc::clone(&cancel);
                    handle.update(move |u, _| {
                        if !cancel.load(Ordering::Relaxed) {
                            u.github.quick.installation = Some(installation);
                        }
                    });
                },
            ),
        };
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if key.is_ok() {
            let cancel = Arc::clone(&cancel);
            handle.update(move |u, _| {
                if !cancel.load(Ordering::Relaxed) {
                    u.github.quick.rechecking = true;
                }
            });
        }
        let result = key.map(|key| key.discover(&registration));
        handle.update(move |u, _| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            u.github.quick.cancel = None;
            u.github.quick.code = None;
            u.github.quick.rechecking = false;
            u.busy = false;
            let localize = |err: String| {
                if u.korean {
                    device::korean_help(&err).to_owned()
                } else {
                    err
                }
            };
            match result {
                Ok(Ok(verified)) => review_access(u, verified, base, saved),
                Ok(Err((key, err))) => {
                    if !saved {
                        u.github.quick.retry = Some((registration, key));
                    }
                    u.message = localize(err);
                }
                Err(err) => u.message = localize(err),
            }
        });
    });
}

fn review_access(u: &mut Ui, verified: Verified, base: Config, saved: bool) {
    u.github.quick.installation = None;
    let plan = verified.plan().clone();
    u.app_mode = true;
    u.hybrid = false;
    u.github.organization = plan.organization;
    u.github.automatic = plan.github_auto;
    u.github.pool = plan.free_pool.is_some();
    u.target = TextEdit::new(plan.repositories.join(", "));
    u.github.review = Some(Review {
        base,
        plan,
        source: if saved { Source::Saved } else { Source::New },
        ids: None,
        page: 0,
        candidate: None,
        verified: Some(verified),
    });
    u.step = 3;
    u.message.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_use_the_verified_installation_and_owner_type() {
        let mut cfg = Config::default();
        cfg.github.target = "acme/private-web".into();
        cfg.github.installation_id = "5678".into();
        assert!(settings_url(&cfg, true).is_none());
        cfg.github.app_organization = Some(true);
        assert_eq!(
            settings_url(&cfg, true).as_deref(),
            Some("https://github.com/organizations/acme/settings/installations/5678"),
        );
        assert_eq!(
            settings_url(&cfg, false).as_deref(),
            Some("https://github.com/organizations/acme/settings/apps"),
        );
        cfg.github.app_organization = Some(false);
        assert_eq!(
            settings_url(&cfg, true).as_deref(),
            Some("https://github.com/settings/installations/5678"),
        );
        cfg.github.installation_id = "5678/other".into();
        assert!(settings_url(&cfg, true).is_none());
        cfg.github.target = "../private-web".into();
        assert!(settings_url(&cfg, false).is_none());
    }
}
