//! Users can sign in before installation. Keep the device grant in memory
//! while they request approval, then refresh without entering a second code.
use super::*;
mod publisher;
use device::public::{Choices, Connection};
use std::collections::BTreeSet;

pub(in crate::ui::github_setup) struct State {
    pinned: bool,
    publisher: Option<publisher::Publisher>,
    connection: Option<Connection>,
    choices: Choices,
    selected: BTreeSet<usize>,
    page: usize,
    filter: TextEdit,
    base: Option<Config>,
}

impl State {
    pub(super) fn new(pinned: bool) -> Self {
        Self {
            pinned,
            publisher: None,
            connection: None,
            choices: Choices::default(),
            selected: BTreeSet::new(),
            page: 0,
            filter: TextEdit::new(""),
            base: None,
        }
    }
    pub(super) fn reset(&mut self) {
        *self = Self::new(self.pinned);
    }
    fn set_list(&mut self, choices: Choices) {
        self.choices = choices;
        self.page = 0;
        self.filter = TextEdit::new("");
        self.selected.clear();
        if self.choices.repositories.len() == 1 {
            self.selected.insert(0);
        }
    }
}

fn state(u: &mut Ui) -> &mut State {
    u.github.quick.public.as_mut().expect("active public setup")
}

pub(super) fn enter(u: &mut Ui, _: &mut Tx) {
    let quick = &mut u.github.quick;
    let mut pinned = quick.saved;
    if !quick.saved {
        pinned = device::public::preset().is_some();
        quick.profile = TextEdit::new(device::public::preset().unwrap_or(""));
    }
    quick.shared = false;
    quick.public = Some(State::new(pinned));
    u.github.pool = true;
    u.github.automatic = false;
    prerequisites::suggest_limits(u);
    u.message.clear();
}

fn install(u: &mut Ui, tx: &mut Tx) {
    if let Ok(app) = device::App::parse(&u.github.quick.profile.text) {
        if tx.open_url_redacted(&app.install_url()).is_err() {
            u.message = app.install_url();
        }
    }
}

fn welcome(s: &Ui, t: tok::Theme, public: &State) -> El {
    let q = &s.github.quick;
    let title = if public.pinned {
        device::App::parse(&q.profile.text)
            .map(|a| a.slug)
            .unwrap_or_default()
    } else {
        s.tr("Public GitHub App", "공개 GitHub 앱").to_owned()
    };
    let mut view = col().gap(18.).child(
        row()
            .center_y()
            .gap(10.)
            .child(icon(visual::GLOBE, 19., t.indicator))
            .child(heading(t, &title).min_w(0.).grow(1.).wrap_anywhere())
            .child(subtle(
                "leave-public",
                visual::BACK,
                s.tr("Other options", "다른 연결 방법"),
                t,
                leave_alternatives,
            )),
    );
    if !public.pinned {
        view = view.child(
            col()
                .gap(7.)
                .child(caption(
                    t,
                    s.tr(
                        "Paste the App link shared by the publisher",
                        "배포자가 공유한 GitHub 앱 주소를 붙여 넣으세요.",
                    ),
                ))
                .child(field("public-link", &q.profile, t, |u| {
                    &mut u.github.quick.profile
                })),
        );
    }
    view=view.child(panel(t).gap(14.)
        .child(heading(t,s.tr("Sign in to find your repositories","로그인하면 내 저장소를 찾을 수 있어요")))
        .child(visual::hint(t,visual::USER,s.tr("Sign in with GitHub, then choose your account or organization.",
            "GitHub로 로그인하고 개인 계정이나 조직을 선택하세요.")))
        .child(visual::hint(t,visual::REPO,s.tr("Choose which private repositories this Mac can run. If needed, install the App on GitHub first.",
            "이 Mac에서 실행할 비공개 저장소를 고르세요. 처음이라면 GitHub에서 앱 설치를 안내합니다."))))
        .child(visual::hint(t,visual::SHIELD,s.tr("The publisher can manage runners and update variables in all repositories granted on GitHub, even those you skip on this Mac.",
            "이 Mac에서 고르지 않은 저장소도 GitHub에서 허용했다면 운영자가 러너를 관리하고 변수를 변경할 수 있습니다.")));
    if !public.pinned {
        view = view.child(row().child(subtle(
            "register-public",
            visual::TOOLS,
            s.tr("Publisher only · Register an App", "배포자용 공개 앱 등록"),
            t,
            |u, _| {
                state(u).publisher = Some(publisher::Publisher::new());
                u.message.clear();
            },
        )));
    }
    view
}

pub(super) fn view(s: &Ui, t: tok::Theme, public: &State) -> El {
    if let Some(publisher) = &public.publisher {
        if s.busy {
            return panel(t).child(heading(
                t,
                s.tr(
                    "Checking the public App…",
                    "공개 앱 정보와 권한을 확인하고 있습니다…",
                ),
            ));
        }
        return publisher::view(s, t, publisher);
    }
    if s.busy {
        return shared::challenge(s, t);
    }
    let c = &public.choices;
    if c.login.is_empty() {
        return welcome(s, t, public);
    }
    let mut view = col().gap(13.).child(
        row()
            .center_y()
            .gap(8.)
            .child(visual::status(&format!("@{}", c.login), visual::good(t)))
            .child(row().grow(1.))
            .child(subtle(
                "refresh-accounts",
                visual::REFRESH,
                s.tr("Refresh", "새로고침"),
                t,
                |u, _| start(u, Action::Refresh),
            ))
            .child(subtle(
                "public-reset",
                visual::BACK,
                s.tr("Start over", "다시 로그인"),
                t,
                |u, _| {
                    state(u).reset();
                    u.message.clear();
                },
            )),
    );
    if c.accounts.is_empty() {
        return view.child(panel(t)
            .child(heading(t,s.tr("Allow access on GitHub","GitHub에서 저장소 접근 허용")))
            .child(caption(t,s.tr("Install the App for your account or organization. Choose Only select repositories and select trusted private repositories.",
                "앱을 설치할 계정을 고르고 Only select repositories에서 비공개 저장소만 선택하세요.")))
            .child(row().child(button("public-install",s.tr("Install on GitHub ↗","GitHub에서 앱 설치 ↗"),t,install))))
            .child(visual::hint(t,visual::SHIELD,s.tr("If your organization needs approval, ask an owner. Once approved, check again here.",
                "조직에서 승인 요청이 뜨면 소유자에게 승인을 요청하세요. 승인 후 이 화면에서 설치를 다시 확인하세요.")));
    }
    let selected = c.selected.and_then(|i| c.accounts.get(i));
    let mut top = row().center_y().gap(9.);
    if let Some((owner, org)) = selected {
        top = top
            .child(icon(
                if *org { visual::ORG } else { visual::USER },
                18.,
                t.indicator,
            ))
            .child(heading(t, owner).grow(1.).min_w(0.).wrap_anywhere());
        if c.accounts.len() > 1 {
            top = top.child(button(
                "public-accounts",
                s.tr("Switch account", "계정 변경"),
                t,
                |u, _| {
                    let p = state(u);
                    let mut choices = p.choices.clone();
                    choices.selected = None;
                    choices.repositories.clear();
                    p.set_list(choices);
                    u.message.clear();
                },
            ));
        }
        view=view.child(top).child(caption(t,if *org {
            s.tr("Choose repositories for this Mac. GitHub and Blacksmith require blocking $0 limits.",
                "이 Mac에서 실행할 저장소를 선택하세요. GitHub와 Blacksmith는 $0 초과 사용 차단이 필요합니다.")
        }else{
            s.tr("Personal repositories run self-hosted jobs on this Mac only.",
                "개인 저장소의 self-hosted 작업은 이 Mac에서만 실행됩니다.")
        }));
        if c.repositories.is_empty() {
            return view.child(visual::hint(t,visual::ALERT,s.tr("No active private repositories with admin access. Check your role and the App’s repository access.",
                "관리 권한이 있는 비공개 저장소가 없습니다. 내 권한과 앱 설치 범위를 확인하세요.")))
                .child(row().child(button("public-install",s.tr("Review on GitHub ↗","GitHub에서 권한 확인 ↗"),t,install)));
        }
    } else {
        view = view.child(heading(
            t,
            s.tr("Choose a GitHub account", "GitHub 계정 선택"),
        ));
    }
    view.child(picker(s, t, public)).child(row().child(subtle(
        "public-install",
        visual::OPEN,
        s.tr("Manage App access on GitHub", "GitHub에서 설치 범위 변경"),
        t,
        install,
    )))
}

pub(super) fn action(s: &Ui, t: tok::Theme, public: &State) -> El {
    if let Some(publisher) = &public.publisher {
        return publisher::action(s, publisher);
    }
    let choices = &public.choices;
    if choices.login.is_empty() {
        primary(
            "public-login",
            s.tr("Sign in with GitHub", "GitHub로 로그인"),
            |u, _| start(u, Action::Login),
        )
    } else if choices.accounts.is_empty()
        || choices.selected.is_some() && choices.repositories.is_empty()
    {
        primary(
            "public-retry",
            s.tr("Check installation", "설치 다시 확인"),
            |u, _| start(u, Action::Refresh),
        )
    } else if choices.selected.is_none() {
        caption(
            t,
            s.tr(
                "Select an account to continue",
                "계정을 선택하면 계속됩니다",
            ),
        )
    } else if public.selected.is_empty() {
        caption(
            t,
            s.tr(
                "Choose at least one repository",
                "저장소를 하나 이상 선택하세요",
            ),
        )
    } else {
        let n = public.selected.len();
        let label = if s.korean {
            format!("저장소 {n}개 확인")
        } else {
            format!("Review selection ({n})")
        };
        primary("public-confirm", &label, |u, _| start(u, Action::Confirm))
    }
}

const PAGE: usize = 4;
fn picker(s: &Ui, t: tok::Theme, p: &State) -> El {
    let choices = &p.choices;
    let repos = choices.selected.is_some();
    let count = if repos {
        choices.repositories.len()
    } else {
        choices.accounts.len()
    };
    let title = |i: usize| {
        if repos {
            &choices.repositories[i]
        } else {
            &choices.accounts[i].0
        }
    };
    let mut list = col().gap(6.);
    if count > PAGE {
        list = list
            .child(caption(t, s.tr("Filter by name", "이름으로 검색")))
            .child(field("public-search", &p.filter, t, |u| {
                &mut state(u).filter
            }));
    }
    let query = p.filter.text.trim().to_ascii_lowercase();
    let filtered = (0..count)
        .filter(|i| title(*i).to_ascii_lowercase().contains(&query))
        .collect::<Vec<_>>();
    let pages = filtered.len().div_ceil(PAGE);
    let page = p.page.min(pages.saturating_sub(1));
    if filtered.is_empty() {
        return list.child(caption(t, s.tr("No matches", "검색 결과가 없습니다.")));
    }
    for &i in filtered.iter().skip(page * PAGE).take(PAGE) {
        let on = repos && p.selected.contains(&i);
        let label = title(i);
        let mark = if repos {
            visual::REPO
        } else if choices.accounts[i].1 {
            visual::ORG
        } else {
            visual::USER
        };
        let detail = if repos {
            if on {
                s.tr("Selected", "선택됨")
            } else {
                s.tr("Select", "선택")
            }
        } else if choices.accounts[i].1 {
            s.tr("Organization", "조직")
        } else {
            s.tr("Personal", "개인")
        };
        let mut item = row()
            .key(format!(
                "public-{}-{i}",
                if repos { "repo" } else { "account" }
            ))
            .role("button")
            .focusable(true)
            .label(format!("{label} · {detail}"))
            .center_y()
            .gap(10.)
            .px(14.)
            .py(11.)
            .radius(10.)
            .fill(if on { t.indicator.alpha(0.08) } else { t.card })
            .border(
                1.,
                if on {
                    t.indicator.alpha(0.63)
                } else {
                    t.card_border
                },
            )
            .hover(t.hover)
            .press(t.press)
            .on_press(move |u: &mut Ui, _: &mut Tx| {
                if repos {
                    let picked = &mut state(u).selected;
                    if !picked.insert(i) {
                        picked.remove(&i);
                    }
                    u.message.clear();
                } else {
                    start(u, Action::Select(i));
                }
            })
            .child(icon(
                mark,
                17.,
                if on { t.indicator } else { t.text_secondary },
            ))
            .child(
                text(label)
                    .font(TextStyle::new(14., 560.))
                    .color(t.text)
                    .grow(1.)
                    .min_w(0.)
                    .wrap_anywhere(),
            );
        if repos {
            let mut check = row()
                .size(18., 18.)
                .radius(5.)
                .center()
                .border(1., if on { brand() } else { t.control_off });
            if on {
                check = check
                    .fill(brand())
                    .child(icon(visual::CHECK, 14., rune::Color::WHITE));
            }
            item = item.child(check);
        } else {
            item = item
                .child(caption(t, detail))
                .child(icon(visual::RIGHT, 15., t.text_secondary));
        }
        list = list.child(item);
    }
    if pages > 1 {
        let mut nav = row()
            .gap(12.)
            .center_y()
            .child(caption(t, &format!("{} / {pages}", page + 1)))
            .child(row().grow(1.));
        if page > 0 {
            nav = nav.child(button(
                "public-prev",
                s.tr("Previous", "이전 목록"),
                t,
                move |u, _| state(u).page = page - 1,
            ));
        }
        if page + 1 < pages {
            nav = nav.child(button(
                "public-next",
                s.tr("Next", "다음 목록"),
                t,
                move |u, _| state(u).page = page + 1,
            ));
        }
        list = list.child(nav);
    }
    list
}

#[derive(Clone, Copy)]
enum Action {
    Login,
    Refresh,
    Select(usize),
    Confirm,
}

fn start(u: &mut Ui, action: Action) {
    if u.busy || u.step != 2 || u.github.review.is_some() || u.github.quick.public.is_none() {
        return;
    }
    let (Some(snap), Some(handle)) = (&u.snapshot, u.handle.clone()) else {
        return;
    };
    if !snap.workers.is_empty() {
        u.message = u
            .tr(
                "Pause and wait for active jobs to finish.",
                "일시정지 후 작업이 끝날 때까지 기다려 주세요.",
            )
            .into();
        return;
    }
    let base = snap.config.clone();
    let Ok(mut app) = device::App::parse(&u.github.quick.profile.text) else {
        u.message = u
            .tr(
                "Enter the GitHub App name or its github.com/apps/ link.",
                "공유받은 GitHub 앱 이름이나 github.com/apps/ 주소를 입력하세요.",
            )
            .into();
        return;
    };
    let reconnect = u.github.quick.saved && base.github.device_public;
    let p = state(u);
    if p.base.as_ref().is_some_and(|config| config != &base) {
        p.reset();
        u.message = u
            .tr(
                "Settings changed. Please sign in again.",
                "설정이 변경됐습니다. 다시 로그인하세요.",
            )
            .into();
        return;
    }
    let mut conn = p.connection.take();
    let picked = p.selected.iter().copied().collect::<Vec<_>>();
    let cancel = Arc::new(AtomicBool::new(false));
    u.github.quick.cancel = Some(Arc::clone(&cancel));
    u.github.quick.code = None;
    u.busy = true;
    u.message.clear();
    std::thread::spawn(move || {
        let mut run = || -> Result<Option<Verified>, String> {
            if let Action::Login = action {
                if reconnect {
                    app.pin_saved_app(&base.github)?;
                }
                conn = Some(device::public::login(&app, &cancel, |code| {
                    let cancel = Arc::clone(&cancel);
                    handle.update(move |u, _| {
                        if !cancel.load(Ordering::Relaxed) {
                            u.github.quick.code = Some(code);
                        }
                    });
                })?);
            } else {
                let session = conn.as_mut().ok_or("Sign in again.")?;
                match action {
                    Action::Select(index) => session.select(index)?,
                    Action::Refresh => session.refresh()?,
                    Action::Confirm => return session.confirm(&picked).map(Some),
                    Action::Login => unreachable!(),
                }
            }
            Ok(None)
        };
        let result = run();
        handle.update(move |u, _| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            u.busy = false;
            u.github.quick.cancel = None;
            u.github.quick.code = None;
            let unchanged = u
                .snapshot
                .as_ref()
                .is_some_and(|s| s.config == base && s.workers.is_empty());
            let Some(p) = &mut u.github.quick.public else {
                return;
            };
            if !unchanged {
                p.reset();
                u.message = u
                    .tr(
                        "Jobs started or settings changed. Try again.",
                        "작업이 시작되었거나 설정이 바뀌었습니다. 다시 시도하세요.",
                    )
                    .into();
                return;
            }
            p.connection = conn;
            match result {
                Ok(Some(verified)) => review_access(u, verified, base, false),
                Ok(None) => {
                    p.base = Some(base);
                    if let Some(session) = &p.connection {
                        p.set_list(session.choices().clone());
                    }
                }
                Err(err) => {
                    u.message = if u.korean {
                        device::korean_help(&err).to_owned()
                    } else {
                        err
                    };
                }
            }
        });
    });
}

#[cfg(any(debug_assertions, test))]
impl Quick {
    pub(in crate::ui) fn demo_public(&mut self, screen: &str) {
        self.shared = false;
        self.profile = TextEdit::new("https://github.com/apps/acme-ci");
        let mut p = State::new(!matches!(screen, "link" | "publisher"));
        if screen == "publisher" {
            p.publisher = Some(publisher::Publisher::new());
        }
        if matches!(screen, "accounts" | "repos" | "install" | "many") {
            let mut choices = Choices {
                login: "minji".into(),
                ..Choices::default()
            };
            if screen != "install" {
                choices.accounts = vec![
                    ("minji".into(), false),
                    ("acme".into(), true),
                    ("studio-labs".into(), true),
                ];
            }
            if matches!(screen, "repos" | "many") {
                choices.selected = Some(1);
                choices.repositories = vec![
                    "acme/api".into(),
                    "acme/dashboard".into(),
                    "acme/mobile".into(),
                    "acme/web".into(),
                ];
                if screen == "many" {
                    choices.repositories.push("acme/tools".into());
                }
            }
            p.set_list(choices);
            if screen == "repos" {
                p.selected.extend([0, 3]);
            }
        }
        self.public = Some(p);
    }
}
