use super::*;
use minirunner_host::env::{running_containers, Container, ListError};

const PAGE_SIZE: usize = 5;

#[derive(Default)]
pub(super) struct Viewer {
    pub preview: bool,
    runtime: Option<LinuxRuntime>,
    result: Option<Result<Vec<Container>, ListError>>,
    page: usize,
    request: u64,
}

fn runtime(ui: &Ui) -> Option<LinuxRuntime> {
    if ui.containers.preview {
        Some(ui.runtime)
    } else {
        ui.snapshot
            .as_ref()
            .map(|snap| snap.config.runners.linux_runtime)
    }
}

pub(super) fn preview(ui: &mut Ui) {
    if ui.busy || ui.step != 1 || !ui.wizard {
        return;
    }
    ui.containers.preview = true;
    load(ui, true);
}

fn leave_preview(ui: &mut Ui) {
    ui.containers.preview = false;
    ui.containers.request += 1;
    ui.containers.result = None;
    ui.containers.runtime = None;
    ui.containers.page = 0;
}

pub(super) fn load(ui: &mut Ui, refresh: bool) {
    let (Some(runtime), Some(handle)) = (runtime(ui), ui.handle.clone()) else {
        return;
    };
    let Some(request) = ui.containers.begin(runtime, refresh) else {
        return;
    };
    std::thread::spawn(move || {
        let result = running_containers(runtime);
        handle.update(move |ui, _| {
            ui.containers.complete(request, result);
        });
    });
}

impl Viewer {
    fn begin(&mut self, runtime: LinuxRuntime, refresh: bool) -> Option<u64> {
        if self.runtime == Some(runtime) && (!refresh || self.result.is_none()) {
            return None;
        }
        self.runtime = Some(runtime);
        self.result = None;
        self.page = 0;
        self.request += 1;
        Some(self.request)
    }

    fn complete(&mut self, request: u64, result: Result<Vec<Container>, ListError>) {
        if self.request == request {
            self.result = Some(result);
        }
    }
}

fn short(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.into();
    }
    let mut prefix: String = value.chars().take(limit - 1).collect();
    prefix.push('…');
    prefix
}

pub(super) fn view(s: &Ui, t: tok::Theme) -> El {
    let viewer = &s.containers;
    let context = runtime(s)
        .and_then(LinuxRuntime::docker_context)
        .unwrap_or("—");
    let mut controls = row().gap(12.).center_y().child(
        text(format!(
            "{} · {context}",
            s.tr("Running containers", "실행 중인 컨테이너")
        ))
        .font(type_::BODY)
        .color(t.text),
    );
    if viewer.preview {
        controls = controls.child(button(
            "return-runtime",
            s.tr("Back to setup", "설정으로 돌아가기"),
            t,
            |ui, _| leave_preview(ui),
        ));
    }
    if viewer.result.is_some() {
        controls = controls.child(button(
            "refresh-containers",
            s.tr("Refresh", "새로고침"),
            t,
            |ui, _| load(ui, true),
        ));
    }
    let body = col().gap(10.).child(controls);
    let message = |msg: &str| text(msg).font(type_::BODY).color(t.text_secondary).wrap();
    let rows = match &viewer.result {
        None => return body.child(message(s.tr("Loading…","불러오는 중…"))),
        Some(Err(ListError::Unreachable)) => return body.child(message(s.tr(
            "Cannot reach the selected Docker engine. Check the CLI, runtime and context, then refresh.",
            "선택한 Docker 엔진에 연결할 수 없습니다. CLI, 실행 환경과 컨텍스트 확인 후 새로고침하세요."))),
        Some(Err(ListError::NonLocal)) => return body.child(message(s.tr("Only local Unix socket contexts are supported.", "로컬 Unix 소켓 컨텍스트만 지원됩니다."))),
        Some(Err(ListError::InvalidOutput)) => return body.child(message(s.tr("Could not read the container list.","컨테이너 목록을 읽을 수 없습니다."))),
        Some(Ok(rows)) if rows.is_empty() => return body.child(message(s.tr("No running containers in this context.","이 컨텍스트에 실행 중인 컨테이너가 없습니다."))),
        Some(Ok(rows)) => rows,
    };
    let start = viewer.page * PAGE_SIZE;
    let mut body = body.child(
        row()
            .px(12.)
            .child(message(s.tr("Name / Image", "이름 / 이미지")).grow(1.))
            .child(message(s.tr("Status", "상태"))),
    );
    for item in rows.iter().skip(start).take(PAGE_SIZE) {
        body = body.child(
            col()
                .gap(4.)
                .px(12.)
                .py(9.)
                .fill(t.card)
                .radius(radius::MD)
                .child(
                    row()
                        .center_y()
                        .child(
                            text(short(&item.name, 45))
                                .grow(1.)
                                .font(type_::LABEL)
                                .color(t.text),
                        )
                        .child(
                            text(short(&item.status, 35))
                                .font(type_::LABEL)
                                .color(t.text),
                        ),
                )
                .child(message(&short(&item.image, 74))),
        );
    }
    let mut pages = row().gap(12.).center_y().child(message(&format!(
        "{}–{} / {}",
        start + 1,
        (start + PAGE_SIZE).min(rows.len()),
        rows.len()
    )));
    if start > 0 {
        pages = pages.child(button(
            "containers-prev",
            s.tr("Previous", "이전"),
            t,
            |ui, _| ui.containers.page = ui.containers.page.saturating_sub(1),
        ));
    }
    if start + PAGE_SIZE < rows.len() {
        pages = pages.child(button(
            "containers-next",
            s.tr("Next", "다음"),
            t,
            |ui, _| ui.containers.page += 1,
        ));
    }
    body.child(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_uses_unsaved_choice_and_return_ignores_outstanding_results() {
        let mut ui = init_placeholder();
        for selected in [LinuxRuntime::Docker, LinuxRuntime::Colima] {
            ui.runtime = selected;
            preview(&mut ui); // No handle or host. No Docker process is started.
            assert_eq!(runtime(&ui), Some(selected));
            let request = ui.containers.begin(selected, true).unwrap();
            leave_preview(&mut ui);
            ui.containers.complete(request, Ok(vec![]));
            assert!(ui.containers.result.is_none());
            assert!(ui.wizard && ui.step == 1 && !ui.containers.preview);
            assert_eq!(ui.runtime, selected);
            assert!(ui.snapshot.is_none());
        }
    }

    #[test]
    fn refresh_is_explicit_and_late_results_cannot_replace_another_context() {
        let mut viewer = Viewer::default();
        let first = viewer.begin(LinuxRuntime::Docker, true).unwrap();
        assert!(viewer.begin(LinuxRuntime::Docker, true).is_none());
        let second = viewer.begin(LinuxRuntime::Colima, false).unwrap();
        viewer.complete(first, Ok(vec![]));
        assert!(viewer.result.is_none());
        viewer.complete(second, Err(ListError::Unreachable));
        assert_eq!(viewer.result, Some(Err(ListError::Unreachable)));
        assert!(viewer.begin(LinuxRuntime::Colima, false).is_none());
        let third = viewer.begin(LinuxRuntime::Colima, true).unwrap();
        viewer.complete(third, Ok(vec![]));
        assert_eq!(viewer.result, Some(Ok(vec![])));
    }
}
