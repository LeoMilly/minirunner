use super::*;
use minirunner_core::github::CheckRun;
use minirunner_core::workflow::{
    actions_url, editor_url, runs_on, Template, AUTO_CALLER, AUTO_MATRIX,
};

#[derive(Default)]
pub(super) struct Guide {
    index: usize,
    pending: bool,
    request: u64,
    existing: bool,
    notice: String,
    run: Option<(String, CheckRun)>,
    hybrid: bool,
}

impl Guide {
    pub(super) fn cancel_pending(&mut self) {
        self.pending = false;
        self.request = self.request.wrapping_add(1);
        self.notice.clear();
    }
}

fn repositories(config: &Config) -> Vec<&str> {
    let g = &config.github;
    if config.is_fixed() {
        return minirunner_core::fixed::repositories(g)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
    }
    match g.scope {
        Scope::Org => Vec::new(),
        Scope::Repo if g.repositories.is_empty() => vec![&g.target],
        Scope::Repo => g.repositories.iter().map(String::as_str).collect(),
    }
}

pub(super) fn selected(s: &Ui) -> Option<&str> {
    let names = repositories(&s.snapshot.as_ref()?.config);
    names.get(s.guide.index).or_else(|| names.first()).copied()
}

pub(super) fn select(u: &mut Ui, index: usize) {
    u.guide = Guide {
        index,
        existing: u.guide.existing,
        request: u.guide.request.wrapping_add(1),
        ..Default::default()
    };
    u.navigate(Tab::Router);
}

fn open(u: &mut Ui, tx: &mut Tx, url: &str) {
    if tx.open_url_redacted(url).is_err() {
        u.guide.notice = u
            .tr(
                "Cannot open GitHub. Use the copy button and paste into your repository.",
                "GitHub를 열지 못했습니다. 복사 버튼을 눌러 저장소에 붙여 넣으세요.",
            )
            .into();
    }
}

fn copy(u: &mut Ui, tx: &mut Tx, content: String) {
    tx.copy(content);
    u.guide.notice = u
        .tr("Copied to the clipboard.", "클립보드에 복사했습니다.")
        .into();
}

enum Response {
    Editor(String),
    Run(Option<CheckRun>),
}

fn fetch(u: &mut Ui, editor: Option<Template>) {
    let (Some(repo), Some(handle), Some(snap)) = (
        selected(u).map(str::to_owned),
        u.handle.clone(),
        u.snapshot.as_ref(),
    ) else {
        return;
    };
    if u.guide.pending {
        return;
    }
    let config = snap.config.clone();
    let host = Arc::clone(&u.host);
    u.guide.pending = true;
    u.guide.request = u.guide.request.wrapping_add(1);
    let request = u.guide.request;
    u.guide.notice = u.tr("Checking GitHub…", "GitHub 확인 중…").into();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()
            .and_then(|runtime| {
                runtime.block_on(async {
                    if config.is_fixed() {
                        let selection = minirunner_core::fixed::Selection::saved(&config.github)?;
                        let review = minirunner_core::fixed::inspect_selection(&selection)
                            .await
                            .ok()?;
                        if !review.matches(&config.github) {
                            return None;
                        }
                        let checked = review.repositories.into_iter().find(|r| r.name == repo)?;
                        return if editor.is_some() {
                            Some(Response::Editor(checked.default_branch))
                        } else {
                            Some(Response::Run(
                                minirunner_core::fixed::latest_check(&checked).await.ok()?,
                            ))
                        };
                    }
                    let api = host.workflow_client(&repo).await.ok()?;
                    let branch = api.private_branch().await.ok()?;
                    if editor.is_some() {
                        Some(Response::Editor(branch))
                    } else {
                        Some(Response::Run(api.latest_check().await.ok()?))
                    }
                })
            });
        handle.update(move |u, tx| {
            if u.guide.request != request {
                return;
            }
            u.guide.pending = false;
            u.guide.notice.clear();
            if u.wizard
                || u.tab != Tab::Router
                || selected(u) != Some(repo.as_str())
                || u.snapshot.as_ref().is_none_or(|v| v.config != config)
            {
                return;
            }
            match result {
                Some(Response::Editor(branch)) => {
                    let Some(template) = editor else { return };
                    let contents = template.render(&config);
                    let url = editor_url(&repo, &branch, template, &contents);
                    tx.copy(contents);
                    u.guide.notice = u.tr(
                        "Review and commit on GitHub. If the editor is empty, paste the copied YAML.",
                        "GitHub에서 내용을 검토하고 커밋하세요. 편집기가 비어 있으면 복사된 YAML을 붙여 넣으세요.",
                    ).into();
                    if let Some(url) = url {
                        open(u, tx, &url);
                    }
                }
                Some(Response::Run(Some(run))) => u.guide.run = Some((repo, run)),
                Some(Response::Run(None)) => {
                    u.guide.run = None;
                    u.guide.notice = u.tr(
                        "No run found. Commit minirunner.yml to the default branch, then open Actions → MiniRunner check.",
                        "실행 기록이 없습니다. 기본 브랜치에 minirunner.yml을 커밋한 뒤 Actions → MiniRunner check를 확인하세요.",
                    ).into();
                }
                None => {
                    u.guide.run = None;
                    u.guide.notice = u.tr(
                        "Check your network, private repository access and GitHub App permissions. You can also copy the YAML manually.",
                        "네트워크와 비공개 저장소의 GitHub 앱 권한을 확인하세요. YAML을 직접 복사할 수도 있습니다.",
                    ).into();
                }
            }
        });
    });
}

fn picker(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let names = repositories(&snap.config);
    let mut row = row()
        .gap(10.)
        .center_y()
        .child(icon(visual::REPO, 19., t.indicator))
        .child(
            heading(
                t,
                selected(s).unwrap_or_else(|| {
                    s.tr(
                        "Choose a private repository on GitHub",
                        "GitHub에서 비공개 저장소를 선택하세요",
                    )
                }),
            )
            .grow(1.)
            .min_w(0.)
            .truncate(),
        );
    if names.len() > 1 && !s.guide.pending {
        let n = names.len();
        let i = s.guide.index.min(n - 1);
        row = row
            .child(caption(t, &format!("{} / {n}", i + 1)))
            .child(button(
                "repo-prev",
                s.tr("Previous", "이전"),
                t,
                move |u, _| select(u, (i + n - 1) % n),
            ))
            .child(button(
                "repo-next",
                s.tr("Next", "다음"),
                t,
                move |u, _| select(u, (i + 1) % n),
            ));
    }
    row
}

pub(super) fn switch(u: &mut Ui, existing: bool) {
    if u.guide.existing != existing {
        u.guide.existing = existing;
        u.guide.cancel_pending();
    }
}

fn code(t: tok::Theme, source: &str) -> El {
    let mut body = col()
        .gap(6.)
        .px(15.)
        .py(14.)
        .radius(9.)
        .fill(ink(t, 0x10131c, 0xf1f4fb))
        .border(1., t.separator);
    for line in source.lines() {
        let (key, rest) = line.split_once(':').unwrap_or((line, ""));
        body = body.child(
            row()
                .gap(5.)
                .center_y()
                .child(
                    text(format!("{key}:"))
                        .font(TextStyle::new(13., 540.).mono())
                        .color(t.indicator),
                )
                .child(
                    text(rest.trim())
                        .font(TextStyle::new(13., 490.).mono())
                        .color(t.text)
                        .min_w(0.)
                        .grow(1.)
                        .wrap_anywhere(),
                ),
        );
    }
    body
}

fn file(s: &Ui, t: tok::Theme, template: Template) -> El {
    let mut actions = row().center_y().gap(9.);
    if selected(s).is_some() && !s.guide.pending {
        actions = actions.child(primary(
            "create",
            s.tr("Copy & open GitHub editor", "복사하고 GitHub 편집기 열기"),
            move |u, _| fetch(u, Some(template)),
        ));
    }
    actions = actions.child(subtle(
        "copy-test",
        visual::COPY,
        s.tr("Copy YAML", "YAML 복사"),
        t,
        move |u, tx| {
            if let Some(snap) = &u.snapshot {
                copy(u, tx, template.render(&snap.config));
            }
        },
    ));
    col()
        .gap(14.)
        .child(
            row()
                .center_y()
                .gap(9.)
                .px(14.)
                .py(12.)
                .radius(9.)
                .fill(ink(t, 0x10131c, 0xf1f4fb))
                .border(1., t.separator)
                .child(icon(visual::CODE, 17., t.indicator))
                .child(
                    text(template.path())
                        .font(TextStyle::new(13., 500.).mono())
                        .color(t.text),
                ),
        )
        .child(actions)
}

fn test_run(s: &Ui, t: tok::Theme) -> El {
    let instructions = s.tr(
        "Commit the file to print the runner name without checking out your code. To run it again, go to Actions → MiniRunner check → Run workflow.",
        "파일을 커밋하면 저장소 코드를 내려받지 않고 러너 이름을 출력합니다. 다시 실행하려면 Actions → MiniRunner check → Run workflow를 선택하세요.",
    );
    let mut test = panel(t)
        .child(heading(t, s.tr("Check your connection", "연결 테스트")))
        .child(caption(t, instructions));
    if selected(s).is_some() && !s.guide.pending {
        test = test.child(
            row()
                .gap(9.)
                .center_y()
                .child(button(
                    "check-run",
                    s.tr("Check latest run", "최근 실행 확인"),
                    t,
                    |u, _| fetch(u, None),
                ))
                .child(subtle(
                    "actions",
                    visual::OPEN,
                    s.tr("Open Actions", "Actions 열기"),
                    t,
                    |u, tx| {
                        if let Some(url) = selected(u).and_then(actions_url) {
                            open(u, tx, &url);
                        }
                    },
                )),
        );
    }
    if let Some((repo, run)) = &s.guide.run {
        if selected(s) == Some(repo.as_str()) {
            let id = run.id;
            let label = match run.status.as_str() {
                "success" => s.tr("Passed", "성공"),
                "failure" => s.tr("Failed", "실패"),
                "in_progress" => s.tr("Running", "실행 중"),
                "queued" => s.tr("Queued", "대기 중"),
                "cancelled" => s.tr("Canceled", "취소됨"),
                other => other,
            };
            test = test.child(button(
                "run-logs",
                &format!("MiniRunner check  ·  {label}  ·  #{}  ↗", id),
                t,
                move |u, tx| {
                    if let Some(url) = selected(u).and_then(actions_url) {
                        open(u, tx, &format!("{url}/runs/{id}"))
                    }
                },
            ));
        }
    }
    test
}

fn auto_ci(s: &Ui, t: tok::Theme) -> El {
    let instructions = s.tr(
        "Add the route job from the example, include route in your job’s needs, then update runs-on. Keep your build steps.",
        "예제의 route 작업을 추가하고 기존 작업의 needs에 route를 포함한 뒤 runs-on을 바꾸세요. 빌드 단계는 그대로 유지합니다.",
    );
    let examples = row()
        .gap(14.)
        .child(subtle(
            "auto-caller",
            visual::COPY,
            s.tr("Copy single job", "단일 작업 예제 복사"),
            t,
            |u, tx| copy(u, tx, AUTO_CALLER.into()),
        ))
        .child(subtle(
            "auto-matrix",
            visual::COPY,
            s.tr("Copy parallel jobs", "병렬 작업 예제 복사"),
            t,
            |u, tx| copy(u, tx, AUTO_MATRIX.into()),
        ));
    col()
        .gap(16.)
        .child(
            panel(t)
                .gap(14.)
                .child(heading(
                    t,
                    s.tr(
                        "1. Save the reusable workflow",
                        "1. 재사용할 배정 파일 저장",
                    ),
                ))
                .child(file(s, t, Template::Router)),
        )
        .child(
            panel(t)
                .child(heading(
                    t,
                    s.tr("2. Connect your build", "2. 기존 빌드 연결"),
                ))
                .child(caption(t, instructions))
                .child(code(
                    t,
                    "needs: route\nruns-on: ${{ needs.route.outputs.runner }}",
                ))
                .child(examples),
        )
}

fn local_ci(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let pool = snap.config.router.free_pool;
    let instructions = if pool.is_some_and(|p| p.hosted()) {
        s.tr("Replace the job’s runs-on line. Remove any old route dependency. GitHub reads MINIRUNNER to choose the runner.",
            "기존 작업의 runs-on만 바꾸세요. 이전에 추가한 route 의존성은 제거합니다. GitHub가 MINIRUNNER 값으로 러너를 선택합니다.")
    } else {
        s.tr(
        "In your existing workflow, replace the job’s runs-on line. Keep its steps.",
        "기존 워크플로에서 원하는 작업의 runs-on 한 줄만 바꾸세요. 나머지 단계는 그대로 유지합니다.",
    )
    };
    panel(t)
        .gap(14.)
        .child(heading(
            t,
            if pool.is_some() {
                s.tr("One job, one line", "배정 작업 없이 한 줄로 연결")
            } else {
                s.tr("Run a job on this Mac", "이 Mac에서 실행할 작업 지정")
            },
        ))
        .child(caption(t, instructions))
        .child(code(t, &runs_on(&snap.config)))
        .child(row().child(subtle(
            "copy-label",
            visual::COPY,
            s.tr("Copy runs-on", "runs-on 복사"),
            t,
            |u, tx| {
                if let Some(snap) = &u.snapshot {
                    copy(u, tx, runs_on(&snap.config));
                }
            },
        )))
}

fn hybrid_guide(s: &Ui, t: tok::Theme) -> El {
    let instructions = s.tr(
        "Set up the shared ledger and secrets first. Save route.yml under .github/workflows/ before using the caller. Hosted jobs may incur charges.",
        "공유 장부와 시크릿을 먼저 설정하세요. 호출 예제를 사용하려면 .github/workflows/ 아래에 route.yml을 저장하세요. 호스팅 비용이 발생할 수 있습니다.",
    );
    let copies = row()
        .gap(10.)
        .child(button(
            "hybrid-copy",
            s.tr("Copy caller", "호출 예제 복사"),
            t,
            |u, tx| {
                copy(
                    u,
                    tx,
                    include_str!("../../../../examples/hybrid.yml").into(),
                )
            },
        ))
        .child(button(
            "copy-router",
            s.tr("Copy router jobs", "배정 작업 복사"),
            t,
            |u, tx| {
                if let Some(snap) = &u.snapshot {
                    copy(u, tx, snap.route_yaml.clone());
                }
            },
        ));
    panel(t).child(caption(t, instructions)).child(copies)
}

pub(super) fn view(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let auto = snap.config.router.github_auto;
    let pool = snap.config.router.free_pool;
    let existing = s.guide.existing;
    let mut page = col().gap(16.).child(picker(s, snap, t)).child(
        segments(t, s.tr("Workflow type", "워크플로 유형"))
            .child(segment(
                "new-test",
                visual::PLAY,
                s.tr("First run", "첫 실행"),
                !existing,
                t,
                |u, _| switch(u, false),
            ))
            .child(segment(
                "use-ci",
                visual::BRANCH,
                s.tr("Existing CI", "기존 CI"),
                existing,
                t,
                |u, _| switch(u, true),
            )),
    );
    if pool.is_some() {
        page = page.child(free_pool::signal(s, snap, t));
    } else if auto {
        page = page.child(activity::signal(s, snap, t));
    }
    if !s.guide.notice.is_empty() {
        page = page.child(
            text(s.guide.notice.clone())
                .font(type_::TITLE)
                .color(t.indicator)
                .wrap(),
        );
    }
    if !existing {
        let detail = if pool.is_some_and(|p| p.hosted()) {
            s.tr("One check job reads MINIRUNNER. If it is unset, the job waits for a self-hosted runner.",
                "check 작업 하나가 MINIRUNNER를 읽습니다. 값이 비어 있으면 자체 호스팅 러너를 기다립니다.")
        } else if auto {
            s.tr("GitHub checks free slots before each build. Choose a job count in Actions to test parallel routing.",
            "GitHub가 빌드 전에 Mac의 여유 슬롯을 확인합니다. Actions에서 작업 수를 지정하면 병렬 배정을 시험할 수 있습니다.")
        } else {
            s.tr(
                "This private test waits for your Mac if it is busy or offline.",
                "비공개 저장소에서 실행합니다. 이 Mac이 바쁘거나 꺼져 있으면 작업이 대기합니다.",
            )
        };
        page = page
            .child(
                panel(t)
                    .gap(14.)
                    .child(heading(
                        t,
                        s.tr("Add the test workflow", "테스트 워크플로 추가"),
                    ))
                    .child(caption(t, detail))
                    .child(file(s, t, Template::Check { automatic: auto })),
            )
            .child(test_run(s, t));
    } else if auto {
        page = page.child(auto_ci(s, t));
    } else {
        page = page.child(local_ci(s, snap, t));
    }
    if pool.is_some() || snap.config.is_fixed() {
        page = page.child(visual::hint(t,visual::SHIELD,
            s.tr("Only connect trusted private projects. Other matching self-hosted runners can also receive the job.",
                "신뢰하는 비공개 프로젝트만 연결하세요. self-hosted 라벨이 같은 다른 러너도 이 작업을 받을 수 있습니다.")));
    }
    if auto {
        let warning = s.tr(
            "The routing job and ubuntu-latest builds may incur charges. GitHub Auto has no spending cap.",
            "배정 작업과 ubuntu-latest 빌드에는 요금이 발생할 수 있습니다. GitHub 자동 배정에는 자체 예산 한도가 없습니다.",
        );
        page = page.child(visual::hint(t, visual::ALERT, warning));
    }
    if snap.config.router.enabled {
        page = page.child(button(
            "advanced-workflow",
            s.tr(
                "Advanced · Budgeted Hybrid routing",
                "고급 · 하이브리드 예산 배정",
            ),
            t,
            |u, _| u.guide.hybrid = !u.guide.hybrid,
        ));
        if s.guide.hybrid {
            page = page.child(hybrid_guide(s, t));
        }
    }
    page
}
