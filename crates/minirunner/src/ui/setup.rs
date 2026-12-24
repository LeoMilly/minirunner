use super::*;

fn rail(s: &Ui, t: tok::Theme, width: f32, height: f32) -> El {
    let bg = ink(t, 0x161a25, 0xeef2fa);
    let mut steps = col();
    for (index, title, subtitle) in [
        (
            1,
            s.tr("This Mac", "이 Mac"),
            s.tr("Select a runtime", "실행 환경 선택"),
        ),
        (
            2,
            s.tr("GitHub", "GitHub"),
            s.tr("Connect repositories", "비공개 저장소 연결"),
        ),
        (
            3,
            s.tr("Review & start", "확인 및 시작"),
            s.tr("Set resource limits", "작업 수와 메모리 설정"),
        ),
    ] {
        let active = s.step == index;
        let done = s.step > index;
        let ink = if active {
            t.indicator
        } else if done {
            visual::good(t)
        } else {
            t.text_secondary
        };
        let mut dot = row()
            .size(30., 30.)
            .radius(15.)
            .center()
            .fill(if active {
                brand()
            } else if done {
                ink.alpha(0.12)
            } else {
                t.control_track
            })
            .border(
                1.,
                if active {
                    rgb(0x9db1ff).alpha(0.45)
                } else {
                    t.separator
                },
            )
            .motion(tok::motion::SNAPPY);
        dot = dot.child(if done {
            icon(visual::CHECK, 18., ink)
        } else {
            text(index.to_string())
                .font(TextStyle::new(14., 610.))
                .color(if active { rune::Color::WHITE } else { ink })
        });
        steps = steps.child(
            row().gap(13.).center_y().child(dot).child(
                col()
                    .gap(4.)
                    .child(
                        text(title)
                            .font(TextStyle::new(15., if active { 660. } else { 560. }))
                            .color(if active || done {
                                t.text
                            } else {
                                t.text_secondary
                            }),
                    )
                    .child(
                        text(subtitle)
                            .font(TextStyle::new(12.5, 420.))
                            .color(if active { ink } else { t.text_secondary }),
                    ),
            ),
        );
        if index < 3 {
            steps = steps.child(
                row().pl(14.).py(2.).child(
                    row()
                        .w(2.)
                        .h(if height < 600. { 16. } else { 29. })
                        .radius(1.)
                        .fill(if done { ink.alpha(0.45) } else { t.control_off }),
                ),
            );
        }
    }
    col()
        .w(width)
        .h_full()
        .py(if height < 600. { 22. } else { 32. })
        .gradient(bg, ink(t, 0x191f31, 0xe6edfb))
        .child(row().px(28.).child(product(s, t)))
        .child(col().grow(0.7).min_h(28.))
        .child(steps.px(30.))
        .child(col().grow(0.8).min_h(8.))
        .child(row().center().child(visual::stack(
            t,
            (width - 8.).min((height - 330.) * 1.22),
            true,
        )))
        .child(col().grow(0.45).min_h(6.))
        .child(row().px(21.).child(language(s, t)))
}

pub(super) fn view(s: &Ui, t: tok::Theme, (width, height): (f32, f32)) -> El {
    let content = col()
        .key(format!(
            "setup-{}-{}-{}-{}-{}-{}",
            s.step,
            s.mode.fixed,
            s.install.review,
            s.containers.preview,
            s.busy,
            s.message.is_empty()
        ))
        .min_w(0.)
        .grow(1.)
        .h_full()
        .scroll(rune::ScrollSpec::default());
    if s.step == 1 && s.containers.preview {
        return content.child(col().w_full().padding(28.).child(containers::view(s, t)));
    }
    if s.step == 1 && s.install.review {
        return content.child(install::view(s, t));
    }
    let compact = height < 620.;
    let rail_width = (width * 0.28).clamp(234., 306.);
    let padding = ((width - rail_width - 582.) / 2.).max(28.);
    let title = match s.step {
        1 => s.tr(
            "Run GitHub Actions on your Mac",
            "이 Mac에서 GitHub Actions 실행",
        ),
        2 if modes::show_choices(s) => s.tr("How should jobs run?", "러너를 어떻게 운영할까요?"),
        2 => s.tr("Connect private repositories", "비공개 저장소 연결"),
        _ => s.tr("Review your setup", "시작 전 확인"),
    };
    let title_row = row().center_y().gap(10.).child(
        text(title)
            .font(TextStyle::new(if width < 900. { 25. } else { 28. }, 660.))
            .color(t.text)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    let mut page = col()
        .key("wizard")
        .w_full()
        .px(padding)
        .pt(if s.step == 2 && modes::show_choices(s) {
            if compact {
                18.
            } else {
                34.
            }
        } else if compact {
            26.
        } else {
            ((height - 525.) * 0.40).clamp(36., 105.)
        })
        .pb(20.)
        .gap(if s.step == 2 {
            if compact {
                12.
            } else {
                18.
            }
        } else if compact {
            18.
        } else {
            25.
        })
        .child(title_row);
    if s.step == 2 && modes::show_choices(s) {
        page = page.child(modes::choices(s, t, compact));
    }
    if !s.message.is_empty() {
        let tone = if s.busy {
            t.indicator
        } else {
            visual::warning(t)
        };
        let mark = if s.busy {
            visual::REFRESH
        } else {
            visual::ALERT
        };
        page = page.child(
            row()
                .key("setup-message")
                .gap(10.)
                .px(14.)
                .py(12.)
                .radius(10.)
                .fill(tone.alpha(0.09))
                .child(icon(mark, 17., tone))
                .child(
                    text(s.message.clone())
                        .font(type_::LABEL)
                        .color(tone)
                        .grow(1.)
                        .min_w(0.)
                        .wrap_anywhere(),
                ),
        );
    }
    page = page.child(match s.step {
        1 => prerequisites::view(s, t),
        2 if s.mode.fixed => modes::form(s, t),
        2 => github_setup::view(s, t),
        _ if s.mode.fixed => modes::review(s, t),
        _ => limits(s, t),
    });
    let mut body = col().grow(1.).min_w(0.).h_full().child(content.child(page));
    if !s.busy {
        let actions = actions(s, t);
        body = body.child(
            col()
                .px(padding)
                .pb(if compact { 18. } else { 32. })
                .child(visual::rule(t))
                .child(actions.pt(if compact { 14. } else { 21. })),
        );
    }
    row()
        .key("wizard-layout")
        .w_full()
        .h_full()
        .child(rail(s, t, rail_width, height))
        .child(row().w(1.).h_full().fill(t.separator))
        .child(body)
}

fn actions(s: &Ui, t: tok::Theme) -> El {
    let mut actions = row().center_y().gap(10.);
    if s.step == 3 || (s.step == 2 && s.github.review.is_none() && prerequisites::uses_linux(s)) {
        actions = actions.child(subtle(
            "back",
            visual::BACK,
            s.tr("Back", "이전"),
            t,
            |u, _| {
                u.step -= 1;
                if u.step == 1 {
                    prerequisites::check(u, false)
                }
                u.message.clear();
            },
        ));
    }
    if s.snapshot
        .as_ref()
        .is_some_and(|v| v.config.onboarding_completed)
    {
        actions = actions.child(button(
            "cancel-setup",
            s.tr("Cancel setup", "설정 취소"),
            t,
            |u, _| {
                u.wizard = false;
                if let Some(config) = u.snapshot.as_ref().map(|v| v.config.clone()) {
                    load_wizard(u, &config);
                }
                u.message.clear();
            },
        ));
    }
    actions = actions.child(row().grow(1.));
    match s.step {
        1 if prerequisites::ready(s) => {
            actions = actions.child(primary(
                "next",
                s.tr("Continue to GitHub", "GitHub 연결로 계속"),
                |u, _| prerequisites::check(u, true),
            ));
        }
        2 if s.mode.fixed => {
            actions = actions.child(primary(
                "check-fixed",
                if s.mode.organization {
                    s.tr("Check group", "그룹 확인")
                } else {
                    s.tr("Check repositories", "저장소 확인")
                },
                |u, _| modes::verify(u),
            ));
        }
        2 if github_setup::can_connect(s) => {
            actions = actions.child(github_setup::connect_button(s, t))
        }
        2 if !s.app_mode || github_setup::ready(s) => {
            actions = actions.child(primary(
                "next",
                s.tr("Review settings", "설정 검토"),
                |u, _| {
                    if !u.app_mode {
                        if u.target.text.trim().is_empty()
                            || (u.pat.text.trim().is_empty()
                                && u.snapshot
                                    .as_ref()
                                    .is_none_or(|x| !x.credentials.pat_configured))
                        {
                            u.message = u
                                .tr(
                                    "Enter a target and a GitHub PAT or reuse your saved token.",
                                    "저장소와 GitHub PAT를 입력하거나 저장된 토큰을 사용하세요.",
                                )
                                .into();
                            return;
                        }
                    } else if !github_setup::ready(u) {
                        return;
                    }
                    u.step = 3;
                    u.message.clear();
                },
            ));
        }
        3 if s.mode.fixed => {
            if modes::ready(s) {
                actions = actions.child(primary("finish", &modes::confirm_label(s), |u, _| {
                    finish_setup(u)
                }));
            } else {
                actions = actions.child(caption(
                    t,
                    s.tr(
                        "Go back to check the repository again.",
                        "이전 단계에서 저장소를 다시 확인하세요.",
                    ),
                ));
            }
        }
        3 if !s.app_mode || github_setup::ready(s) => {
            actions = actions.child(primary(
                "finish",
                s.tr("Save to Keychain and start", "키체인에 저장하고 시작"),
                |u, _| finish_setup(u),
            ));
        }
        3 => {
            actions = actions.child(
                caption(
                    t,
                    s.tr(
                        "Go back to check access again after active jobs finish.",
                        "작업이 끝나면 이전 단계에서 권한을 다시 확인하세요.",
                    ),
                )
                .min_w(0.)
                .grow(1.),
            );
        }
        _ => {}
    }
    actions
}

fn limits(s: &Ui, t: tok::Theme) -> El {
    let mut page = col().gap(14.);
    if let Some(review) = &s.github.review {
        page = page.child(
            panel(t)
                .child(github_setup::summary(s, review, t))
                .child(github_setup::final_scope(s, review, t)),
        );
    } else {
        page = page.child(
            panel(t)
                .child(heading(t, s.tr("GitHub target", "GitHub 대상")))
                .child(
                    text(s.target.text.clone())
                        .font(type_::BODY)
                        .color(t.text)
                        .wrap_anywhere(),
                ),
        );
    }
    let summary = if s.korean {
        format!(
            "동시 작업 최대 {}개  ·  작업당 {} GB",
            s.slots.text, s.memory.text
        )
    } else {
        format!(
            "Up to {} concurrent jobs  ·  {} GB each",
            s.slots.text, s.memory.text
        )
    };
    let mut budget = panel(t).child(
        row()
            .center_y()
            .gap(10.)
            .child(heading(t, &summary).grow(1.).min_w(0.).truncate())
            .child(button(
                "adjust",
                if s.adjust_limits {
                    s.tr("Hide limits", "한도 접기")
                } else {
                    s.tr("Edit limits", "한도 조정")
                },
                t,
                |u, _| u.adjust_limits = !u.adjust_limits,
            )),
    );
    if s.adjust_limits {
        budget = budget.child(
            row()
                .gap(14.)
                .child(
                    col()
                        .grow(1.)
                        .flex_basis(0.)
                        .gap(6.)
                        .child(caption(
                            t,
                            s.tr("Concurrent jobs (1–8)", "동시 작업 수 (1~8)"),
                        ))
                        .child(field("slots", &s.slots, t, |u| {
                            u.limits_edited = true;
                            &mut u.slots
                        })),
                )
                .child(
                    col()
                        .grow(1.)
                        .flex_basis(0.)
                        .gap(6.)
                        .child(caption(
                            t,
                            s.tr("Memory per job (1–12 GB)", "작업당 메모리 (1~12 GB)"),
                        ))
                        .child(field("memory", &s.memory, t, |u| {
                            u.limits_edited = true;
                            &mut u.memory
                        })),
                ),
        );
    }
    page.child(budget.child(caption(t,s.tr("MiniRunner adjusts concurrency as CPU and available memory change.",
        "CPU 사용량과 여유 메모리에 맞춰 실행할 작업 수를 자동으로 조절합니다."))))
        .child(caption(t,s.tr("Only connect repositories you trust. Saving lets jobs with your label run on this Mac. Existing workflow files stay unchanged.",
        "신뢰할 수 있는 저장소만 연결하세요. 저장하면 지정된 라벨의 작업이 이 Mac에서 실행될 수 있습니다. 기존 워크플로 파일은 유지됩니다.")))
}
