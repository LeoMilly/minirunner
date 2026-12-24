//! Keep fixed registration completely separate from the automatic App/PAT draft.
use super::*;
mod count;
mod sharing;
pub(super) use count::{confirm_label, count_label};
use minirunner_core::{
    config::{AuthMode, OsMode, MAX_RUNNERS},
    fixed::{self, Review},
};
pub(super) use sharing::repositories;

pub(super) struct Selection {
    pub fixed: bool,
    pub count: u32,
    pub target: TextEdit,
    pub organization: bool,
    pub owner: TextEdit,
    pub group: TextEdit,
    pub review: Option<(Config, Review)>,
    copied: bool,
}

impl Selection {
    pub fn empty() -> Self {
        Self {
            fixed: false,
            count: fixed::DEFAULT_COUNT,
            target: TextEdit::new(""),
            review: None,
            organization: false,
            owner: TextEdit::new(""),
            group: TextEdit::new("MiniRunner"),
            copied: false,
        }
    }
    pub fn from_config(c: &Config) -> Self {
        let new = !c.onboarding_completed
            && c.github.app_id.is_empty()
            && c.github.auth_mode == AuthMode::GithubApp
            && c.runners.os_mode == OsMode::Linux
            && !c.router.enabled
            && !c.router.github_auto
            && c.router.free_pool.is_none();
        let group = c.github.fixed.as_ref().and_then(|f| f.group());
        let name = if c.is_fixed() && group.is_none() {
            fixed::repositories(&c.github)
                .into_iter()
                .map(|(n, _)| n)
                .collect::<Vec<_>>()
                .join(", ")
        } else if c.github.scope == Scope::Repo && c.github.repositories.len() <= 1 {
            fixed::repository(&c.github.target).unwrap_or_default()
        } else {
            String::new()
        };
        Self {
            fixed: c.is_fixed() || new,
            count: if c.is_fixed() {
                c.runners.max_concurrent
            } else {
                fixed::DEFAULT_COUNT
            },
            target: TextEdit::new(name),
            organization: group.is_some(),
            owner: TextEdit::new(group.map_or("", |g| &g.owner)),
            group: TextEdit::new(group.map_or("MiniRunner", |g| &g.name)),
            ..Self::empty()
        }
    }
}

pub(super) fn show_choices(s: &Ui) -> bool {
    !s.busy
        && s.github.review.is_none()
        && s.github.quick.can_switch()
        && s.snapshot
            .as_ref()
            .is_some_and(|snap| snap.config.runners.os_mode == OsMode::Linux)
}

fn select(s: &mut Ui, fixed: bool) {
    if s.mode.fixed == fixed || !show_choices(s) {
        return;
    }
    s.mode.fixed = fixed;
    s.mode.review = None;
    s.message.clear();
    s.mode.copied = false;
    s.limits_edited = false;
    if let Some(snap) = &s.snapshot {
        s.slots = TextEdit::new(snap.config.runners.max_concurrent.to_string());
        s.memory = TextEdit::new(snap.config.runners.container_memory_gb.to_string());
    }
    prerequisites::suggest_limits(s);
}

pub(super) fn choices(s: &Ui, t: tok::Theme, compact: bool) -> El {
    let mut group = row()
        .gap(12.)
        .role("radiogroup")
        .label(s.tr("Runner mode", "러너 운영 방식"));
    for (fixed, key, mark, title, detail) in [
        (
            true,
            "mode-fixed",
            visual::RUNNER,
            s.tr("Fixed runners", "고정 러너"),
            s.tr("1–8 runners · This Mac only", "1~8개 선택 · 이 Mac에서만"),
        ),
        (
            false,
            "mode-auto",
            visual::ROUTE,
            s.tr("Auto routing", "자동 분산"),
            s.tr(
                "One-job runners · Multiple repos",
                "여러 저장소 · 일회용 러너 · 외부 연동",
            ),
        ),
    ] {
        let active = s.mode.fixed == fixed;
        let color = if active {
            t.indicator
        } else {
            t.text_secondary
        };
        let size = if compact { 18. } else { 21. };
        let mut radio = row()
            .size(17., 17.)
            .center()
            .radius(9.)
            .fill(if active { brand() } else { t.card })
            .border(1., if active { brand() } else { t.control_off });
        if active {
            radio = radio.child(icon(visual::CHECK, 12., rune::Color::WHITE));
        }
        let header = row()
            .center_y()
            .gap(9.)
            .child(icon(mark, size, color))
            .child(
                text(title)
                    .font(TextStyle::new(if compact { 15. } else { 16. }, 630.))
                    .color(t.text)
                    .grow(1.)
                    .min_w(0.),
            )
            .child(radio);
        group = group.child(
            col()
                .key(key)
                .label(title)
                .role("radio")
                .checked(active)
                .focusable(true)
                .grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(if compact { 6. } else { 10. })
                .px(if compact { 13. } else { 17. })
                .py(if compact { 11. } else { 16. })
                .radius(13.)
                .fill(if active {
                    ink(t, 0x202b49, 0xeff3ff)
                } else {
                    t.card
                })
                .border(
                    if active { 1.5 } else { 1. },
                    if active { t.indicator } else { t.card_border },
                )
                .motion(tok::motion::SNAPPY)
                .hover(t.hover)
                .press(t.press)
                .on_press(move |u: &mut Ui, _: &mut Tx| select(u, fixed))
                .child(header)
                .child(
                    text(detail)
                        .font(TextStyle::new(if compact { 12. } else { 13. }, 460.))
                        .color(if active {
                            t.indicator
                        } else {
                            t.text_secondary
                        })
                        .wrap(),
                ),
        );
    }
    group
}

pub(super) fn form(s: &Ui, t: tok::Theme) -> El {
    if s.busy {
        return panel(t).child(heading(t, &s.mode.draft())).child(caption(
            t,
            s.tr(
                "Checking visibility and repository access. Nothing will be registered yet.",
                "공개 범위와 관리 권한을 확인합니다. 아직 러너를 등록하지 않습니다.",
            ),
        ));
    }
    sharing::form(s, t)
}

fn localized(s: &Ui, err: String) -> String {
    if !s.korean {
        return err;
    }
    if let Some((name, reason)) = err.split_once(" · ") {
        if fixed::repository(name).is_ok() {
            return format!("{name} · {}", localized(s, reason.into()));
        }
    }
    let msg = if err.starts_with("Enter the organization") {
        "GitHub 조직 이름과 기존 러너 그룹 이름을 입력하세요."
    } else if err.starts_with("Cannot read the organization") {
        "조직 이름과 그룹 이름을 확인하고 GitHub CLI에서 admin:org 권한으로 로그인하세요."
    } else if err.starts_with("Choose a non-inherited") {
        "이 조직에서 만든 그룹을 선택하세요. Selected repositories를 사용하고 공개 저장소 접근을 끄세요."
    } else if err.starts_with("Select at least one") {
        "GitHub 러너 그룹에 신뢰하는 비공개 저장소를 하나 이상 추가하세요."
    } else if err.starts_with("Duplicate repository") || err.starts_with("Select distinct") {
        "같은 저장소가 여러 번 입력됐습니다. 한 번만 입력하세요."
    } else if err.starts_with("The repositories")
        || err.starts_with("The runner group")
        || err.starts_with("The approved")
    {
        "러너 그룹이나 저장소 목록이 변경됐습니다. 연결 범위를 다시 확인하세요."
    } else if err.starts_with("Enter a private") {
        "비공개 저장소를 소유자/저장소 형식이나 GitHub 주소로 입력하세요."
    } else if err.starts_with("Check access") {
        "GitHub CLI를 설치하고 터미널에서 gh auth login을 실행한 뒤 저장소 주소와 권한을 확인하세요."
    } else if err.starts_with("Fixed runners require") {
        "보관되거나 비활성화되지 않은 비공개 저장소만 연결할 수 있습니다."
    } else if err.starts_with("Sign in with") {
        "터미널에서 gh auth login을 실행해 저장소 관리자 계정으로 로그인하세요."
    } else if err.starts_with("Could not register") {
        "등록을 마치지 못했습니다. Docker, 저장소 관리 권한과 Actions 정책을 확인한 뒤 다시 시도하세요. 등록된 러너는 재사용합니다."
    } else if err.starts_with("Cannot verify the saved") {
        "저장된 러너 정보를 확인할 수 없습니다. 선택한 Docker 실행 환경과 러너 볼륨을 확인하세요."
    } else if err.starts_with("Wait for mr-fixed-") {
        "GitHub에서 기존 러너가 오프라인이 되면 다시 시도하세요."
    } else if err.starts_with("Workers active") {
        "러너가 실행 중이거나 설정이 바뀌었습니다. 일시정지 후 저장소를 다시 확인하세요."
    } else if err.starts_with("The repository changed") {
        "저장소 식별자가 바뀌었습니다. 연결할 저장소를 다시 확인하세요."
    } else if err.starts_with("Choose 1–12 GB per runner") {
        "러너 한 개에 필요한 메모리가 부족합니다. 러너당 메모리를 줄이거나 여유 메모리를 확보하세요."
    } else {
        return err;
    };
    msg.into()
}

pub(super) fn verify(u: &mut Ui) {
    check_repository(u, false)
}

fn check_repository(u: &mut Ui, resizing: bool) {
    if !u.mode.fixed || u.busy || u.step != 2 {
        return;
    }
    let name = match u.mode.request() {
        Ok(v) => v,
        Err(e) => {
            u.message = localized(u, e);
            return;
        }
    };
    let (Some(handle), Some(snapshot)) = (u.handle.clone(), u.snapshot.as_ref()) else {
        return;
    };
    let base = snapshot.config.clone();
    let refresh_memory = base.onboarding_completed || u.environment.is_none();
    u.mode.review = None;
    u.busy = true;
    u.message = u
        .tr(
            "Checking the private repository…",
            "비공개 저장소를 확인하고 있습니다…",
        )
        .into();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|rt| rt.block_on(fixed::inspect_selection(&name)));
        let report =
            (refresh_memory && result.is_ok()).then(|| collect_environment(base.cache_root()));
        handle.update(move |u, _| {
            u.busy = false;
            u.message.clear();
            if !u.wizard || !u.mode.fixed || u.step != 2 {
                return;
            }
            match result {
                Ok(repo) if resizing && !repo.matches(&base.github) => {
                    u.message = localized(u, "The repository changed. Review it again.".into());
                }
                Ok(repo) => {
                    if let Some(report) = report {
                        u.environment = Some(report);
                        prerequisites::suggest_limits(u);
                    }
                    u.mode.use_review(&repo);
                    u.mode.review = Some((base, repo));
                    u.step = 3;
                }
                Err(err) => u.message = localized(u, err),
            }
        });
    });
}

pub(super) fn ready(s: &Ui) -> bool {
    s.mode.fixed
        && !s.busy
        && fixed::validate_count(s.mode.count).is_ok()
        && s.mode.review.as_ref().is_some_and(|(base, repo)| {
            s.mode.request().as_ref() == Ok(&repo.selection())
                && s.snapshot.as_ref().is_some_and(|v| {
                    v.config == *base
                        && v.workers.is_empty()
                        && !v.draining
                        && (!base.is_fixed() || editable(s, v))
                })
        })
}

fn previous_count(s: &Ui) -> Option<u32> {
    let (base, repo) = s.mode.review.as_ref()?;
    (repo.matches(&base.github) && base.runners.linux_runtime == s.runtime)
        .then_some(base.runners.max_concurrent)
}

pub(super) fn review(s: &Ui, t: tok::Theme) -> El {
    let review = s.mode.review.as_ref().map(|(_, r)| r);
    let org = review.and_then(|r| r.group.as_ref());
    let title = review.map_or_else(|| s.mode.draft(), Review::names);
    let detail = review
        .filter(|r| r.group.is_some() || r.repositories.len() > 1)
        .map(|r| sharing::summary(s, org, r.repositories.len(), s.mode.count));
    let mut top = panel(t)
        .gap(7.)
        .child(
            row()
                .gap(9.)
                .center_y()
                .child(icon(visual::REPO, 19., t.indicator))
                .child(
                    text(&title)
                        .font(if detail.is_some() {
                            type_::BODY
                        } else {
                            type_::TITLE
                        })
                        .color(t.text)
                        .min_w(0.)
                        .grow(1.)
                        .wrap_anywhere(),
                )
                .child(visual::status(s.tr("Private", "비공개"), visual::good(t))),
        )
        .child(
            text("runs-on: self-hosted")
                .font(TextStyle::new(13., 540.).mono())
                .color(t.indicator),
        );
    if let Some(detail) = detail {
        top = top.child(caption(t, &detail).key("fixed-sharing-summary"));
    }
    if s.mode
        .review
        .as_ref()
        .is_some_and(|(base, _)| base.is_fixed() && base.runners.linux_runtime != s.runtime)
    {
        top = top.child(visual::hint(t, visual::ALERT, s.tr(
            "Each engine has separate registrations and volumes. Your previous runners will stay offline.",
            "실행 환경마다 등록과 저장 공간이 다릅니다. 기존 러너는 오프라인으로 남습니다.",
        )).key("fixed-engine-change"));
    }
    let mut body = col().gap(16.).child(top);
    if !s.busy {
        body = body.child(count::limits(s, t));
    }
    let safety = if org.is_some() {
        s.tr(
        "These repositories share persistent runners. A job can leave files or credentials accessible to later jobs. Share only within one trust boundary.",
        "서로 다른 저장소의 작업이 같은 러너에서 실행되어 파일이나 인증 정보가 남을 수 있습니다. 서로 신뢰하는 저장소끼리만 공유하세요."
    )
    } else {
        s.tr(
        "Runner credentials stay in separate Docker volumes. Files can persist between jobs. GitHub CLI may use your Keychain.",
        "러너 인증 정보는 개별 Docker 볼륨에 저장되며 작업 간에 파일이 남을 수 있습니다. GitHub CLI는 키체인을 사용할 수 있습니다.",
    )
    };
    body = body.child(
        panel(t)
            .child(visual::hint(
                t,
                visual::SHIELD,
                s.tr(
                    "Run only trusted workflows",
                    "신뢰하는 워크플로만 실행하세요",
                ),
            ))
            .child(caption(t, safety)),
    );
    if s.snapshot.as_ref().is_some_and(|snap| snap.manual_pause) {
        body = body.child(caption(
            t,
            s.tr(
                "This Mac will stay paused. Resume it when ready.",
                "저장 후에도 일시정지 상태를 유지합니다. 준비되면 실행을 재개하세요.",
            ),
        ));
    }
    body
}

pub(super) fn finish(u: &mut Ui) {
    if !ready(u) || u.step != 3 {
        return;
    }
    let Some(memory) = u
        .memory
        .text
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|v| (1..=12).contains(v))
    else {
        u.message = u
            .tr(
                "Enter 1–12 GB per runner.",
                "러너당 메모리를 1~12 사이의 정수로 입력하세요.",
            )
            .into();
        return;
    };
    let (Some((base, repo)), Some(handle)) = (u.mode.review.clone(), u.handle.clone()) else {
        return;
    };
    let host = Arc::clone(&u.host);
    let runtime = u.runtime;
    let count = u.mode.count;
    let resizing = previous_count(u).is_some_and(|before| count != before);
    u.busy = true;
    u.message = if u.korean {
        format!("러너 {count}개를 준비하고 있습니다. 첫 다운로드에는 몇 분이 걸릴 수 있습니다…")
    } else {
        format!(
            "Preparing {}. The first download can take a few minutes…",
            count_label(u, count)
        )
    };
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|rt| rt.block_on(host.enable_fixed(&base, &repo, runtime, count, memory)));
        handle.update(move |u, _| {
            u.busy = false;
            let result = result.map_err(|e| localized(u, e));
            let changed = resizing && result.is_ok();
            setup_result(u, result);
            if changed {
                u.navigate(Tab::Priority);
                u.notice = if u.korean {
                    format!("고정 러너 수를 {count}개로 변경했습니다.")
                } else {
                    format!("Saved {}.", count_label(u, count))
                };
            }
        });
    });
}

pub(super) fn settings_title(s: &Ui) -> &'static str {
    if s.snapshot
        .as_ref()
        .is_some_and(|snap| snap.config.is_fixed())
    {
        s.tr("Runner mode", "러너 운영 방식")
    } else {
        s.tr("Runner priority", "러너 우선순위")
    }
}

fn editable(s: &Ui, snap: &Snapshot) -> bool {
    snap.workers.is_empty() && !snap.draining && (!s.supervisor_running || snap.manual_pause)
}

fn edit(s: &mut Ui, resizing: bool) {
    let Some(snapshot) = &s.snapshot else { return };
    if !snapshot.config.is_fixed() || !editable(s, snapshot) || s.busy {
        return;
    }
    let config = snapshot.config.clone();
    load_wizard(s, &config);
    s.wizard = true;
    s.message.clear();
    s.step = 2;
    if resizing {
        // Keep the repository and runtime. Recheck the stored repository ID
        // before presenting the existing count, then recheck again at save.
        check_repository(s, true);
    }
}

pub(super) fn settings(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let saved = &snap.config;
    let group = saved.github.fixed.as_ref().and_then(|f| f.group());
    let repos = fixed::repositories(&saved.github);
    let title = if group.is_some() || repos.len() > 1 {
        sharing::summary(s, group, repos.len(), saved.runners.max_concurrent)
    } else {
        count_label(s, saved.runners.max_concurrent)
    };
    let names = repos.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ");
    let mut head = row()
        .center_y()
        .gap(10.)
        .child(icon(visual::RUNNER, 20., t.indicator))
        .child(heading(t, &title).grow(1.).min_w(0.).wrap_anywhere())
        .child(row().grow(1.));
    if editable(s, snap) {
        head = head.child(primary(
            "change-count",
            s.tr("Change runner count", "러너 수 변경"),
            |u, _| edit(u, true),
        ));
    }
    let mut body = panel(t)
        .child(head)
        .child(text(&names).font(type_::BODY).color(t.indicator).wrap_anywhere())
        .child(caption(t, s.tr(
            "GitHub assigns self-hosted jobs to idle runners. Jobs wait if none are available. There is no automatic cloud fallback.",
            "GitHub가 self-hosted 작업을 빈 러너에 배정합니다. 빈자리가 없으면 대기하며 외부 러너로 자동 전환되지 않습니다.",
        )));
    if !editable(s, snap) {
        body = body.child(visual::hint(
            t,
            visual::PAUSE,
            if snap.manual_pause || snap.draining {
                s.tr(
                    "You can make changes when all runners exit.",
                    "러너가 모두 종료되면 수와 운영 방식을 변경할 수 있습니다.",
                )
            } else {
                s.tr(
                    "Pause and wait for all runners to exit before making changes.",
                    "러너 수나 운영 방식을 바꾸려면 일시정지 후 러너 종료를 기다리세요.",
                )
            },
        ));
    }
    let mut next = panel(t).child(heading(t, s.tr("Repositories and mode","저장소와 운영 방식")))
        .child(caption(t, s.tr(
            "Edit repositories, choose a runner group or switch to auto routing. Unused registrations stay offline for reuse.",
            "저장소를 추가하거나 조직 그룹, 자동 분산으로 전환할 수 있습니다. 사용하지 않는 등록은 오프라인 상태로 보관합니다.",
        )));
    if editable(s, snap) {
        next = next.child(
            row()
                .gap(10.)
                .child(button(
                    "change-mode",
                    s.tr("Edit connection", "연결 변경"),
                    t,
                    |u, _| edit(u, false),
                ))
                .child(button(
                    "change-engine",
                    s.tr("Change engine", "실행 환경 변경"),
                    t,
                    |u, _| open_setup(u, None),
                )),
        );
    }
    let mut registrations = panel(t).child(heading(t, s.tr("Runner names", "러너 이름")));
    for (i, target) in fixed::bindings(&saved.github).into_iter().enumerate() {
        let url = if let Some(g) = target.group {
            format!(
                "https://github.com/organizations/{}/settings/actions/runner-groups",
                g.owner
            )
        } else {
            format!(
                "https://github.com/{}/settings/actions/runners",
                target.name
            )
        };
        let key = if i == 0 {
            "runners-github".to_owned()
        } else {
            format!("runners-github-{i}")
        };
        registrations = registrations.child(
            row()
                .gap(8.)
                .center_y()
                .child(
                    text(target.name)
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(subtle(
                    key,
                    visual::OPEN,
                    s.tr("View on GitHub", "GitHub에서 러너 보기"),
                    t,
                    move |_, tx| {
                        let _ = tx.open_url_redacted(&url);
                    },
                )),
        );
        for slot in target.slots {
            registrations = registrations.child(
                text(slot.name())
                    .font(TextStyle::new(12., 480.).mono())
                    .color(t.text_secondary)
                    .wrap_anywhere(),
            );
        }
    }
    col().gap(16.).child(body).child(next).child(registrations)
}
