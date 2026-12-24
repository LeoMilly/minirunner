//! The fixed-mode count is separate from the automatic routing limits.
use super::*;

pub(in crate::ui) fn count_label(s: &Ui, count: u32) -> String {
    if s.korean {
        format!("고정 러너 {count}개")
    } else if count == 1 {
        "1 fixed runner".into()
    } else {
        format!("{count} fixed runners")
    }
}

pub(in crate::ui) fn confirm_label(s: &Ui) -> String {
    let n = s.mode.count;
    let paused = s.snapshot.as_ref().is_some_and(|snap| snap.manual_pause);
    if s.korean {
        if paused {
            format!("러너 {n}개 설정 저장")
        } else {
            format!("러너 {n}개로 시작")
        }
    } else {
        let action = if paused { "Save" } else { "Start" };
        let noun = if n == 1 { "runner" } else { "runners" };
        format!("{action} {n} {noun}")
    }
}

fn choose(s: &mut Ui, n: u32) {
    if s.busy || !s.mode.fixed || fixed::validate_count(n).is_err() || s.mode.count == n {
        return;
    }
    s.mode.count = n;
    s.message.clear();
    // A user-entered or previously saved memory limit always wins.
    prerequisites::suggest_limits(s);
}

fn picker(s: &Ui, t: tok::Theme) -> El {
    let title = if s
        .mode
        .review
        .as_ref()
        .is_some_and(|(_, r)| r.group.is_none() && r.repositories.len() > 1)
    {
        s.tr("Concurrent runners on this Mac", "이 Mac의 동시 실행 한도")
    } else {
        s.tr("Fixed runners", "고정 러너 수")
    };
    let mut choices = row()
        .key("fixed-count")
        .role("radiogroup")
        .label(title)
        .gap(7.);
    for n in 1..=MAX_RUNNERS {
        let active = n == s.mode.count;
        choices = choices.child(
            row()
                .key(format!("fixed-count-{n}"))
                .role("radio")
                .label(count_label(s, n))
                .checked(active)
                .focusable(true)
                .flex_basis(0.)
                .grow(1.)
                .min_w(0.)
                .h(38.)
                .center()
                .radius(9.)
                .fill(if active { brand() } else { t.card })
                .border(1., if active { brand() } else { t.card_border })
                .motion(tok::motion::SNAPPY)
                .hover(t.hover)
                .press(t.press)
                .on_press(move |u: &mut Ui, _: &mut Tx| choose(u, n))
                .child(
                    text(n.to_string())
                        .font(TextStyle::new(15., if active { 680. } else { 520. }))
                        .color(if active { rune::Color::WHITE } else { t.text }),
                ),
        );
    }
    let mut head = row().center_y().gap(10.).child(heading(t, title));
    if let Some(before) = previous_count(s) {
        let label = if s.korean {
            format!("현재 {before}개")
        } else {
            format!("Currently {before}")
        };
        head = head.child(visual::status(&label, t.text_secondary));
    }
    col().gap(9.).child(head).child(choices)
}

fn memory(s: &Ui, t: tok::Theme) -> El {
    let note = match s.memory.text.trim().parse::<u32>() {
        Ok(gb @ 1..=12) => {
            let total = gb * s.mode.count;
            let over = s.environment.as_ref().and_then(|env| {
                env.runtimes
                    .status(s.runtime)
                    .overcommitted_vm_gb(s.mode.count, gb)
            });
            if let Some(vm) = over {
                let warning = if s.korean {
                    format!("최대 {total}GB로 Docker 메모리({vm:.1}GB)를 넘습니다. 러너 수나 메모리를 줄여 보세요.")
                } else {
                    format!("The {total} GB total exceeds Docker’s {vm:.1} GB. Consider fewer runners or less memory per runner.")
                };
                caption(t, &warning)
                    .key("fixed-memory-warning")
                    .color(visual::warning(t))
            } else {
                let description = if s.korean {
                    format!("합계 최대 {total}GB · 여유 자원에 따라 동시 실행 수가 줄 수 있습니다.")
                } else {
                    format!("Up to {total} GB total. Available resources may limit concurrency.")
                };
                caption(t, &description)
            }
        }
        _ => caption(
            t,
            s.tr("Enter 1–12 GB per runner.", "러너당 1~12GB를 입력하세요."),
        )
        .color(visual::warning(t)),
    };
    row()
        .gap(10.)
        .center_y()
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(4.)
                .child(heading(t, s.tr("Memory per runner", "러너당 메모리")))
                .child(note),
        )
        .child(col().w(70.).child(field("memory", &s.memory, t, |u| {
            u.limits_edited = true;
            &mut u.memory
        })))
        .child(heading(t, "GB"))
}

pub(super) fn limits(s: &Ui, t: tok::Theme) -> El {
    let mut body = col().gap(16.).child(picker(s, t)).child(memory(s, t));
    if previous_count(s).is_some_and(|before| s.mode.count < before) {
        body = body.child(
            caption(
                t,
                s.tr(
                    "Extra registrations stay offline for reuse if you increase the count later.",
                    "남는 러너는 오프라인으로 보관합니다. 수를 늘리면 다시 사용합니다.",
                ),
            )
            .key("fixed-offline-note"),
        );
    }
    body
}
