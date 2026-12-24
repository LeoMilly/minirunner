//! Publisher utilities are only available in an unbound build. GitHub owns
//! registration and consent. We look up public metadata without logging in.
use super::*;

pub(super) struct Publisher {
    owner: TextEdit,
    checked: Option<(String, String)>,
}

impl Publisher {
    pub(super) fn new() -> Self {
        Self {
            owner: TextEdit::new(""),
            checked: None,
        }
    }
    fn profile<'a>(&'a self, raw: &str) -> Option<&'a str> {
        self.checked
            .as_ref()
            .filter(|(input, _)| input == raw.trim())
            .map(|(_, value)| value.as_str())
    }
}

fn register(u: &mut Ui, tx: &mut Tx) {
    let Some(publisher) = state(u).publisher.as_ref() else {
        return;
    };
    let owner = publisher.owner.text.trim();
    let Ok(url) = device::public::registration((!owner.is_empty()).then_some(owner)) else {
        u.message = u
            .tr(
                "Enter an organization login or leave it blank.",
                "조직 이름을 확인하세요. 개인 계정이면 비워 두세요.",
            )
            .into();
        return;
    };
    if tx.open_url_redacted(&url).is_err() {
        u.message = url;
    } else {
        u.message.clear();
    }
}

pub(super) fn view(s: &Ui, t: tok::Theme, publisher: &Publisher) -> El {
    let link = &s.github.quick.profile;
    let title = row()
        .center_y()
        .child(heading(
            t,
            s.tr("Register once for everyone", "배포자용 공개 앱 등록"),
        ))
        .child(row().grow(1.))
        .child(subtle(
            "publisher-back",
            visual::BACK,
            s.tr("Back to sign-in", "로그인으로 돌아가기"),
            t,
            |u, _| {
                state(u).publisher = None;
                u.message.clear();
            },
        ));
    let input = col()
        .gap(7.)
        .child(caption(
            t,
            s.tr(
                "Public App link from GitHub",
                "생성한 공개 앱 주소  ·  github.com/apps/앱이름",
            ),
        ))
        .child(field("publisher-link", link, t, |u| {
            &mut u.github.quick.profile
        }));
    let mut page = col().gap(15.).child(title);
    if let Some(profile) = publisher.profile(&link.text) {
        let Some((slug, _)) = profile.split_once('@') else {
            return page;
        };
        let link = format!("https://github.com/apps/{slug}");
        let dist = profile.to_owned();
        let guidance=s.tr("Share the link with people who opt in. Set MINIRUNNER_PUBLIC_APP during a local build to prefill this link in the public App option.",
            "공개 앱을 쓰려는 사용자에게 주소를 전달하세요. 로컬 빌드 시 MINIRUNNER_PUBLIC_APP을 설정하면 공개 앱을 선택할 때 주소가 미리 채워집니다.");
        let confirm=s.tr("Verified App identifiers and permissions. Test sign-in to confirm Device Flow before sharing.",
            "공개 앱 정보와 권한을 확인했습니다. 배포 전에 직접 로그인해 기기 인증이 되는지 확인하세요.");
        page = page
            .child(input)
            .child(
                panel(t)
                    .child(visual::status(
                        s.tr("App verified", "앱 정보 확인 완료"),
                        visual::good(t),
                    ))
                    .child(caption(t, guidance))
                    .child(
                        row()
                            .gap(10.)
                            .child(button(
                                "copy-public-link",
                                s.tr("Copy App link", "앱 주소 복사"),
                                t,
                                move |u, tx| {
                                    tx.copy(link.clone());
                                    u.message = u
                                        .tr("App link copied.", "앱 주소를 복사했습니다.")
                                        .to_owned();
                                },
                            ))
                            .child(button(
                                "copy-public-profile",
                                s.tr("Copy release value", "배포 설정값 복사"),
                                t,
                                move |u, tx| {
                                    tx.copy(dist.clone());
                                    u.message = u
                                        .tr("Release value copied.", "배포 설정값을 복사했습니다.")
                                        .to_owned();
                                },
                            )),
                    ),
            )
            .child(visual::hint(t, visual::SHIELD, confirm));
    } else {
        let owner = col()
            .gap(7.)
            .child(caption(
                t,
                s.tr(
                    "Organization login · leave blank for a personal account",
                    "앱을 소유할 조직 이름  ·  개인 계정으로 등록하려면 비워 두세요.",
                ),
            ))
            .child(field("publisher-owner", &publisher.owner, t, |u| {
                &mut state(u).publisher.as_mut().unwrap().owner
            }));
        let help=s.tr("Set a unique name and homepage. Select Any account, enable Device Flow and leave expiring tokens on. Check the prefilled permissions.",
            "앱 이름과 홈페이지를 입력하고 Any account와 Enable Device Flow를 선택하세요. 토큰 만료는 켜 두고 미리 입력한 권한을 확인하세요.");
        page = page
            .child(owner)
            .child(row().child(button(
                "open-registration",
                s.tr("Register on GitHub ↗", "GitHub에서 앱 등록 ↗"),
                t,
                register,
            )))
            .child(visual::hint(t, visual::SHIELD, help))
            .child(visual::rule(t))
            .child(input);
    }
    page
}

pub(super) fn action(s: &Ui, publisher: &Publisher) -> El {
    if let Some(profile) = publisher.profile(&s.github.quick.profile.text) {
        let profile = profile.to_owned();
        return primary(
            "test-public",
            s.tr("Test sign-in", "로그인 테스트"),
            move |u, _| {
                state(u).publisher = None;
                state(u).pinned = true;
                u.github.quick.profile = TextEdit::new(&profile);
                u.message.clear();
                start(u, Action::Login);
            },
        );
    }
    primary(
        "check-public",
        s.tr("Check App", "공개 앱 확인"),
        |u, _| {
            if u.busy {
                return;
            }
            let link = u.github.quick.profile.text.trim().to_owned();
            if device::App::parse(&link).is_err() {
                u.message = u
                    .tr(
                        "Paste the App link from GitHub.",
                        "GitHub에서 만든 공개 앱 주소를 입력하세요.",
                    )
                    .into();
                return;
            }
            let Some(handle) = u.handle.clone() else {
                return;
            };
            u.busy = true;
            u.message.clear();
            std::thread::spawn(move || {
                let result = device::public::profile(&link);
                handle.update(move |u, _| {
                    u.busy = false;
                    let Some(form) = u
                        .github
                        .quick
                        .public
                        .as_mut()
                        .and_then(|p| p.publisher.as_mut())
                    else {
                        return;
                    };
                    match result {
                        Ok(value) => form.checked = Some((link, value)),
                        Err(err) => {
                            u.message = if u.korean {
                                device::korean_help(&err).to_owned()
                            } else {
                                err
                            }
                        }
                    }
                });
            });
        },
    )
}
