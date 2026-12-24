//! Sign-in for an App already registered by the user or organization.
use super::*;

pub(super) fn form(s: &Ui, t: tok::Theme) -> El {
    let quick = &s.github.quick;
    let mut form = col().gap(15.);
    let mode = if s.github.pool {
        s.tr("Free pool", "무료 러너 풀")
    } else if s.github.automatic {
        s.tr("GitHub Auto", "GitHub 자동 배정")
    } else {
        s.tr("This Mac", "이 Mac")
    };
    let owner = if quick.organization {
        quick
            .login
            .text
            .trim()
            .strip_prefix("https://github.com/")
            .unwrap_or(quick.login.text.trim())
            .trim_end_matches('/')
    } else {
        s.tr("Personal account", "개인 계정")
    };
    let owner = if owner.is_empty() {
        s.tr("Organization", "조직")
    } else {
        owner
    };
    form = form.child(
        row()
            .gap(12.)
            .center_y()
            .child(icon(visual::ORG, 18., t.indicator))
            .child(heading(t, &format!("{owner}   ·   {mode}")))
            .child(row().grow(1.))
            .child(subtle(
                "manual-app",
                visual::BACK,
                s.tr("Change setup", "연결 방식 변경"),
                t,
                leave_alternatives,
            )),
    );
    if quick.organization && !quick.saved {
        form = form.child(
            col()
                .gap(7.)
                .child(caption(t, s.tr("GitHub organization", "GitHub 조직")))
                .child(field("organization-login", &quick.login, t, |u| {
                    &mut u.github.quick.login
                })),
        );
    }
    let install = button(
        "install-shared",
        s.tr("Install on GitHub ↗", "GitHub에서 앱 설치 ↗"),
        t,
        |u, tx| {
            if let Ok(app) = device::App::parse(&u.github.quick.profile.text) {
                if tx.open_url_redacted(&app.install_url()).is_ok() {
                    u.message.clear();
                    return;
                }
            }
            u.message = u
                .tr(
                    "Check the GitHub App name or link.",
                    "GitHub 앱 이름이나 주소를 확인하세요.",
                )
                .into();
        },
    );
    let mut actions = row().center_y().gap(12.).child(install);
    let admin =
        quick.organization && !quick.saved && s.github.pool && quick.profile.text.trim().is_empty();
    if admin {
        actions = actions.child(subtle(
            "register-team",
            visual::OPEN,
            s.tr("Register a team App", "관리자용 앱 등록"),
            t,
            |u, tx| {
                if let Ok(url) = device::team_url(&u.github.quick.login.text) {
                    if tx.open_url_redacted(&url).is_ok() {
                        u.message.clear();
                        return;
                    }
                }
                u.message = u
                    .tr(
                        "Check the organization name.",
                        "GitHub 조직 이름을 확인하세요.",
                    )
                    .into();
            },
        ));
    }
    let hint = if admin {
        s.tr("Registering an App for your team? Review permissions and check Enable Device Flow on GitHub.",
            "처음 등록하는 관리자라면 GitHub에서 권한을 검토하고 Enable Device Flow를 켜세요.")
    } else {
        s.tr(
            "Verify the publisher and permissions on GitHub. You won't need the App’s private key.",
            "GitHub에서 게시자와 권한을 확인하세요. 앱 개인 키는 필요 없습니다.",
        )
    };
    let instructions=s.tr(
        "Choose Only select repositories and select trusted private repositories. If already installed, go straight to sign-in.",
        "처음 한 번만 Only select repositories에서 신뢰하는 비공개 저장소를 고르세요. 이미 설치했다면 바로 로그인하세요."
    );
    form.child(
        col()
            .gap(7.)
            .child(caption(
                t,
                s.tr(
                    "App name or link from your administrator",
                    "관리자가 공유한 GitHub 앱 이름 또는 주소",
                ),
            ))
            .child(field("github-app-link", &quick.profile, t, |u| {
                &mut u.github.quick.profile
            })),
    )
    .child(visual::rule(t))
    .child(actions)
    .child(caption(t, instructions))
    .child(visual::hint(t, visual::SHIELD, hint))
}

pub(super) fn challenge(s: &Ui, t: tok::Theme) -> El {
    let quick = &s.github.quick;
    let mut card = panel(t);
    if let Some(code) = quick.code.as_ref() {
        let app = device::App::parse(&quick.profile.text)
            .map(|a| a.slug)
            .unwrap_or_default();
        let verify = primary(
            "copy-verify",
            s.tr("Copy code and open GitHub", "코드 복사 후 GitHub 열기"),
            |u, tx| {
                if let Some(code) = u.github.quick.code.clone() {
                    tx.copy(code);
                    if tx.open_url_redacted(device::VERIFY_URL).is_err() {
                        u.message = device::VERIFY_URL.to_owned();
                    }
                }
            },
        );
        let instructions = s.tr(
            "Only approve the App you selected. Keep this code private. This window continues automatically.",
            "선택한 앱이 맞을 때만 승인하세요. 코드는 공유하지 마세요. 승인이 끝나면 자동으로 진행합니다."
        );
        card = card
            .child(heading(
                t,
                s.tr("Enter this code on GitHub", "GitHub에 이 코드를 입력하세요"),
            ))
            .child(caption(t, &format!("{app}   ·   {}", device::VERIFY_URL)))
            .child(
                row().py(14.).child(
                    text(code.clone())
                        .font(TextStyle::new(37., 680.))
                        .color(t.text),
                ),
            )
            .child(row().child(verify))
            .child(caption(t, instructions));
    } else {
        card = card.child(heading(
            t,
            s.tr("Connecting to GitHub…", "GitHub에 연결하고 있습니다…"),
        ));
    }
    card.child(row().child(subtle(
        "cancel-device",
        visual::BACK,
        s.tr("Cancel sign-in", "로그인 취소"),
        t,
        |u, _| {
            if let Some(cancel) = u.github.quick.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            u.github.quick.code = None;
            if let Some(state) = &mut u.github.quick.public {
                state.reset();
            }
            u.busy = false;
            u.message.clear();
        },
    )))
}
