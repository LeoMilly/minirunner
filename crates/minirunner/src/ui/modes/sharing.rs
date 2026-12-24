use super::*;

impl Selection {
    pub(super) fn request(&self) -> Result<fixed::Selection, String> {
        if self.organization {
            fixed::Selection::parse(&self.owner.text, Some(&self.group.text))
        } else {
            fixed::Selection::parse(&self.target.text, None)
        }
    }

    pub(in crate::ui) fn use_review(&mut self, review: &Review) {
        self.organization = review.group.is_some();
        if let Some(group) = &review.group {
            self.owner = TextEdit::new(group.owner.clone());
            self.group = TextEdit::new(group.name.clone());
        } else {
            self.target = TextEdit::new(review.names());
        }
    }

    pub(super) fn draft(&self) -> String {
        if self.organization {
            format!("{} / {}", self.owner.text, self.group.text)
        } else {
            self.target.text.clone()
        }
    }
}

fn change(s: &mut Ui, organization: bool) {
    if s.busy || s.mode.organization == organization {
        return;
    }
    s.mode.organization = organization;
    s.mode.copied = false;
    s.mode.review = None;
    s.message.clear();
    if organization && s.mode.owner.text.is_empty() {
        if let Ok(fixed::Selection::Repositories(repos)) =
            fixed::Selection::parse(&s.mode.target.text, None)
        {
            if let Some((owner, _)) = repos.first().and_then(|s| s.split_once('/')) {
                s.mode.owner = TextEdit::new(owner.to_owned());
            }
        }
    }
}

pub(super) fn form(s: &Ui, t: tok::Theme) -> El {
    let org = s.mode.organization;
    let picker = segments(t, s.tr("Registration scope", "등록 범위"))
        .child(segment(
            "fixed-repositories",
            visual::REPO,
            s.tr("By repository", "저장소별 등록"),
            !org,
            t,
            |u, _| change(u, false),
        ))
        .child(segment(
            "fixed-organization",
            visual::ORG,
            s.tr("Organization group", "조직 러너 그룹"),
            org,
            t,
            |u, _| change(u, true),
        ));
    let mut body = col().gap(12.).child(picker);
    if org {
        body=body.child(row().gap(12.)
            .child(col().min_w(0.).grow(1.).flex_basis(0.).gap(6.)
                .child(heading(t,s.tr("GitHub organization","GitHub 조직")))
                .child(field("fixed-owner",&s.mode.owner,t,|u| { u.message.clear();u.mode.review=None;&mut u.mode.owner })))
            .child(col().min_w(0.).grow(1.).flex_basis(0.).gap(6.)
                .child(heading(t,s.tr("Runner group","러너 그룹")))
                .child(field("fixed-group",&s.mode.group,t,|u| { u.message.clear();u.mode.review=None;&mut u.mode.group }))))
            .child(caption(t,s.tr(
                "Use an existing group with Selected repositories. Disable public access and select trusted private repositories.",
                "GitHub에서 그룹의 접근 범위를 Selected repositories로 설정하고 공개 저장소 접근을 끈 뒤 신뢰하는 비공개 저장소만 선택하세요.")));
    } else {
        body=body.child(col().gap(7.)
            .child(heading(t,s.tr("Private repositories","비공개 저장소")))
            .child(field("fixed-repo",&s.mode.target,t,|u| { u.message.clear();u.mode.review=None;&mut u.mode.target }))
            .child(caption(t,s.tr(
                "Paste a GitHub URL or separate repositories with commas, e.g. acme/web, acme/api.",
                "GitHub 주소를 붙여 넣거나 acme/web, acme/api처럼 쉼표로 구분하세요."))));
    }
    let login = if org {
        "gh auth login -h github.com --web -s admin:org"
    } else {
        "gh auth login --hostname github.com --web"
    };
    let info = if org {
        s.tr("Sign in with organization runner access. GitHub sends jobs from the selected repositories to the same runners.",
            "조직의 러너 관리 권한이 필요합니다. 선택한 저장소의 작업을 GitHub가 같은 러너에 배정합니다.")
    } else {
        s.tr("Use an admin login for each repository. MiniRunner checks queues and moves idle capacity between repositories.",
            "각 저장소의 관리자 계정으로 로그인하세요. MiniRunner가 대기 작업을 확인해 빈자리를 나눠 씁니다.")
    };
    let copy = if s.mode.copied {
        s.tr("Copied · Run in Terminal", "복사됨 · 터미널에서 실행")
    } else {
        "gh auth login"
    };
    let actions = row()
        .gap(12.)
        .center_y()
        .child(subtle(
            "copy-login",
            if s.mode.copied {
                visual::CHECK
            } else {
                visual::COPY
            },
            copy,
            t,
            move |u, tx| {
                tx.copy(login.to_owned());
                u.mode.copied = true;
            },
        ))
        .child(subtle(
            "get-gh",
            visual::OPEN,
            if org {
                s.tr("Runner groups", "러너 그룹 열기")
            } else {
                s.tr("Get GitHub CLI", "GitHub CLI 설치 안내")
            },
            t,
            |u, tx| {
                let url = if u.mode.organization {
                    let owner = u.mode.owner.text.trim();
                    if fixed::Selection::parse(owner, Some("MiniRunner")).is_err() {
                        u.message = u
                            .tr(
                                "Enter the organization login first.",
                                "먼저 조직 이름을 입력하세요.",
                            )
                            .into();
                        return;
                    }
                    format!(
                        "https://github.com/organizations/{owner}/settings/actions/runner-groups"
                    )
                } else {
                    "https://cli.github.com/".into()
                };
                if tx.open_url_redacted(&url).is_err() {
                    u.message = url;
                }
            },
        ));
    body.child(
        panel(t)
            .gap(8.)
            .child(
                row()
                    .center_y()
                    .gap(8.)
                    .child(icon(visual::SHIELD, 18., visual::good(t)))
                    .child(heading(t, s.tr("GitHub CLI login", "GitHub CLI 로그인"))),
            )
            .child(caption(t, info))
            .child(actions),
    )
}

pub(super) fn summary(s: &Ui, group: Option<&fixed::Group>, repos: usize, count: u32) -> String {
    if let Some(g) = group {
        if s.korean {
            format!(
                "{} / {}  ·  저장소 {repos}개가 러너 {count}개 공유",
                g.owner, g.name
            )
        } else {
            format!(
                "{} / {}  ·  {repos} repositories share {count} runners",
                g.owner, g.name
            )
        }
    } else {
        let total = count as usize * repos;
        if s.korean {
            format!(
                "저장소 {repos}개  ·  총 {total}개 등록  ·  이 Mac에서 최대 {count}개 동시 실행"
            )
        } else {
            format!(
                "{repos} repositories  ·  {total} registrations  ·  {count} concurrent on this Mac"
            )
        }
    }
}

pub(in crate::ui) fn repositories(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let cfg = &snap.config;
    let targets = fixed::repositories(&cfg.github);
    let group = cfg.github.fixed.as_ref().and_then(|f| f.group());
    if group.is_none() && targets.len() == 1 {
        return settings(s, snap, t);
    }
    let title = summary(s, group, targets.len(), cfg.runners.max_concurrent);
    let explainer = if group.is_some() {
        s.tr(
            "GitHub assigns jobs to the shared group. The organization controls repository access.",
            "GitHub가 그룹의 빈 러너에 작업을 배정합니다. 저장소 접근 범위는 조직에서 관리합니다.",
        )
    } else {
        s.tr("Only idle runners switch repositories. A dash means the queue has not been checked recently.",
            "작업 중인 러너는 그대로 두고 빈자리만 옮깁니다. 최근 대기 수를 확인할 수 없으면 —로 표시합니다.")
    };
    let mut top = panel(t)
        .child(heading(t, &title).wrap_anywhere())
        .child(caption(t, explainer));
    if editable(s, snap) {
        top = top.child(row().child(button(
            "edit-repositories",
            s.tr("Edit connection", "연결 변경"),
            t,
            |u, _| edit(u, false),
        )));
    } else {
        top = top.child(visual::hint(
            t,
            visual::PAUSE,
            s.tr(
                "Pause and wait for runners to exit to edit access.",
                "연결을 바꾸려면 일시정지 후 러너가 종료될 때까지 기다리세요.",
            ),
        ));
    }
    let mut page = col().gap(14.).child(top);
    for (i, (name, _)) in targets.iter().enumerate() {
        let workers = snap.workers.iter().filter(|w| w.repository == *name);
        let active = workers
            .clone()
            .filter(|w| matches!(w.status.as_str(), "busy" | "draining"))
            .count();
        let count = workers.count();
        let queued = snap
            .repositories
            .iter()
            .find(|r| r.name == *name)
            .filter(|r| {
                r.sampled_at
                    .and_then(|t| snap.now_unix.checked_sub(t))
                    .is_some_and(|age| age <= 60)
            })
            .map(|r| r.queued);
        let detail = if group.is_some() {
            s.tr("Shared group", "조직 그룹 공유").to_owned()
        } else {
            let n = queued.map_or_else(|| "—".to_owned(), |n| n.to_string());
            if s.korean {
                format!("배정된 러너 {count}개  ·  대기 {n}")
            } else {
                format!("{count} assigned  ·  {n} queued")
            }
        };
        let waiting = queued.is_some_and(|n| n > 0);
        let status = if active > 0 {
            if s.korean {
                format!("실행 중 {active}")
            } else {
                format!("{active} running")
            }
        } else if snap.paused {
            s.tr("Paused", "일시정지").to_owned()
        } else if waiting {
            s.tr("Queued", "배정 대기").to_owned()
        } else if !s.supervisor_running {
            s.tr("Stopped", "중지됨").to_owned()
        } else if group.is_none() && count == 0 {
            s.tr("Standby", "대기").to_owned()
        } else {
            s.tr("Idle", "유휴").to_owned()
        };
        page = page.child(
            panel(t).child(
                row()
                    .center_y()
                    .gap(12.)
                    .child(icon(visual::REPO, 19., t.indicator))
                    .child(
                        col()
                            .gap(4.)
                            .grow(1.)
                            .min_w(0.)
                            .child(heading(t, name).truncate())
                            .child(caption(t, &detail)),
                    )
                    .child(visual::status(
                        &status,
                        if active > 0 {
                            visual::good(t)
                        } else if waiting && !snap.paused {
                            t.indicator
                        } else {
                            t.text_secondary
                        },
                    ))
                    .child(subtle(
                        format!("setup-{i}"),
                        visual::RIGHT,
                        s.tr("Workflow", "워크플로"),
                        t,
                        move |u, _| workflow::select(u, i),
                    )),
            ),
        );
    }
    page
}
