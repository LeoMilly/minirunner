use super::*;
use minirunner_core::connect::{Readiness, Runtimes};
use minirunner_host::env::registry_helper;

pub(super) fn uses_linux(ui: &Ui) -> bool {
    ui.snapshot
        .as_ref()
        .is_none_or(|v| v.config.runners.os_mode.uses_linux())
}

pub(super) fn ready(ui: &Ui) -> bool {
    (!ui.install.compose || ui.install.tools.compose)
        && ui
            .environment
            .as_ref()
            .is_some_and(|r| r.runtimes.readiness(ui.runtime) == Readiness::Ready)
}

pub(super) fn check(ui: &mut Ui, advance: bool) {
    let selected = ui.runtime;
    probe(ui, move |ui| {
        if advance && can_advance(ui, selected) {
            ui.step = 2;
        }
    });
}

pub(super) fn probe(ui: &mut Ui, done: impl FnOnce(&mut Ui) + Send + 'static) {
    if ui.busy {
        return;
    }
    let Some(handle) = ui.handle.clone() else {
        return;
    };
    ui.busy = true;
    ui.message.clear();
    ui.environment = None;
    ui.install.selected.clear();
    let root = ui.host.cache_root().unwrap_or_else(|_| "/".into());
    std::thread::spawn(move || {
        let report = collect_environment(root);
        let helper = registry_helper();
        let tools = minirunner_host::tools::Tools::detect(report.runtimes.docker_cli);
        handle.update(move |ui, _| {
            ui.busy = false;
            ui.environment = Some(report);
            ui.helper = helper;
            ui.install.tools = tools;
            done(ui);
        });
    });
}

fn can_advance(ui: &Ui, selected: LinuxRuntime) -> bool {
    ui.step == 1 && ui.runtime == selected && !ui.busy && ready(ui)
}

fn select(ui: &mut Ui, runtime: LinuxRuntime) {
    if !ui.busy {
        ui.runtime = runtime;
        check(ui, false);
    }
}

fn guidance(s: &Ui, facts: Runtimes) -> &'static str {
    use Readiness::*;
    match (s.runtime, facts.readiness(s.runtime)) {
        (LinuxRuntime::Colima, MissingRuntime) if !facts.docker_cli =>
            s.tr("Install Homebrew from brew.sh if needed, then run brew install colima docker in Terminal.",
                 "필요하면 brew.sh에서 Homebrew를 설치한 뒤 터미널에서 brew install colima docker 를 실행하세요."),
        (LinuxRuntime::Colima, MissingRuntime) =>
            s.tr("Install Colima in Terminal with brew install colima (Homebrew at brew.sh).",
                 "터미널에서 brew install colima 를 실행하세요. Homebrew는 brew.sh에서 설치할 수 있습니다."),
        (LinuxRuntime::Docker, MissingRuntime) =>
            s.tr("Install Docker Desktop for Mac from docker.com/products/docker-desktop, then open it.",
                 "docker.com/products/docker-desktop 에서 Mac용 Docker Desktop을 설치하고 여세요."),
        (LinuxRuntime::Colima, MissingCli) =>
            s.tr("Install the Docker CLI with brew install docker (Homebrew at brew.sh). Verify with docker --version.",
                 "brew install docker 로 Docker CLI를 설치하고 docker --version 으로 확인하세요. Homebrew는 brew.sh에서 설치하세요."),
        (LinuxRuntime::Docker, MissingCli) =>
            s.tr("Enable Docker Desktop’s CLI tools or add docker to PATH. Verify with docker --version.",
                 "Docker Desktop의 CLI 도구를 활성화하거나 PATH에 docker를 추가한 뒤 docker --version 으로 확인하세요."),
        (LinuxRuntime::Colima, Stopped) =>
            s.tr("Run colima start --activate=false in Terminal. Verify with colima status, then recheck.",
                 "터미널에서 colima start --activate=false 를 실행하고 colima status 확인 후 다시 검사하세요."),
        (LinuxRuntime::Docker, Stopped) =>
            s.tr("Open Docker Desktop, wait for its engine to start, then recheck.",
                 "Docker Desktop을 열고 엔진이 시작되면 다시 검사하세요."),
        (_, Unreachable) =>
            s.tr("Engine unreachable. Check docker context ls and the selected engine’s socket, then recheck.",
                 "엔진에 연결할 수 없습니다. docker context ls 와 선택한 엔진의 소켓을 확인하고 다시 검사하세요."),
        (_, Ready) => s.tr("Ready. Next verifies the connection again.", "준비 완료. 다음 단계로 이동할 때 연결을 다시 확인합니다."),
    }
}

fn helper_text(s: &Ui) -> &'static str {
    match s.helper {
        HelperStatus::MissingConfigured => s.tr(
            "Configured helper missing from PATH. Even public pulls may fail. Reinstall the named helper or review credsStore / credHelpers in Docker config.json. For osxkeychain: brew install docker-credential-helper.",
            "주의: 설정된 도우미가 PATH에 없어 공개 이미지도 받지 못할 수 있습니다. 해당 도우미를 복구하거나 Docker config.json의 credsStore / credHelpers를 확인하세요. osxkeychain 설치: brew install docker-credential-helper"),
        HelperStatus::Configured => s.tr("Configured helper binaries found on PATH.", "설정된 도우미 실행 파일을 PATH에서 찾았습니다."),
        HelperStatus::Available => s.tr("A helper is available. No explicit helper setting found.", "사용 가능한 도우미가 있습니다. 명시적인 도우미 설정은 없습니다."),
        HelperStatus::Missing => s.tr("No helper found. For macOS Keychain, run brew install docker-credential-helper and verify docker-credential-osxkeychain is on PATH.",
            "도우미가 없습니다. macOS 키체인을 사용하려면 brew install docker-credential-helper 실행 후 PATH에서 docker-credential-osxkeychain 을 확인하세요."),
        HelperStatus::Unknown => s.tr("Helper status unknown. Check Docker’s config.json and your PATH.", "도우미 확인 불가. Docker config.json 과 PATH를 확인하세요."),
    }
}

pub(super) fn view(s: &Ui, t: tok::Theme) -> El {
    let colima = s.runtime == LinuxRuntime::Colima;
    let label = |v: &str| text(v).font(type_::LABEL).color(t.text_secondary).wrap();
    let mut controls = row()
        .gap(10.)
        .child(button(
            "colima",
            if colima { "●   Colima" } else { "Colima" },
            t,
            |u, _| select(u, LinuxRuntime::Colima),
        ))
        .child(button(
            "docker",
            if colima {
                "Docker Desktop"
            } else {
                "●   Docker Desktop"
            },
            t,
            |u, _| select(u, LinuxRuntime::Docker),
        ));
    if !s.busy {
        controls = controls
            .child(button(
                "preview-containers",
                s.tr("View containers", "컨테이너 보기"),
                t,
                |u, _| containers::preview(u),
            ))
            .child(button(
                "review-tools",
                s.tr("Review & install tools", "도구 확인 및 설치"),
                t,
                |u, _| {
                    if !u.busy {
                        u.install.review = true;
                        u.message.clear();
                    }
                },
            ))
            .child(button(
                "recheck",
                s.tr("Recheck", "다시 검사"),
                t,
                |u, _| check(u, false),
            ));
    }
    let body = col()
        .w_full()
        .gap(8.)
        .child(controls)
        .child(label(if colima {
            s.tr(
            "Colima runs the Linux VM. MiniRunner still needs the Docker CLI to manage containers.",
            "Colima는 Linux 가상 머신을 실행합니다. 컨테이너 관리에는 Docker CLI도 필요합니다.",
        )
        } else {
            s.tr(
                "Docker Desktop includes the Docker CLI and engine.",
                "Docker Desktop에는 Docker CLI와 엔진이 포함됩니다.",
            )
        }));
    let Some(report) = &s.environment else {
        return body.child(label(s.tr("Checking prerequisites…", "필수 항목 검사 중…")));
    };
    let facts = report.runtimes;
    let status = facts.status(s.runtime);
    let installed = |ok| {
        if ok {
            s.tr("Installed", "설치됨")
        } else {
            s.tr("Not found", "찾을 수 없음")
        }
    };
    let running = if !status.installed {
        "—"
    } else if status.running {
        s.tr("Running", "실행 중")
    } else {
        s.tr("Stopped", "중지됨")
    };
    let engine = if !facts.docker_cli || !status.running {
        s.tr("Not checked", "미확인")
    } else if status.reachable {
        s.tr("Reachable", "연결됨")
    } else {
        s.tr("Unreachable", "연결 실패")
    };
    let context = s.runtime.docker_context().unwrap();
    let runtime_name = if colima { "Colima" } else { "Docker Desktop" };
    let host = format!(
        "{} {}  ·  {:.1} GB RAM  ·  {:.1} GB {}",
        report.os_name,
        report.os_version,
        report.ram_gb,
        report.disk_free_gb,
        s.tr("disk free", "디스크 여유")
    );
    let compose = if !s.install.compose {
        s.tr("Optional", "선택 사항")
    } else if s.install.tools.compose {
        s.tr("Available", "사용 가능")
    } else {
        s.tr(
            "Required · review tools and recheck",
            "필수 · 도구 확인 후 다시 검사",
        )
    };
    let storage = s.tr(
        "Optional registry helpers store private logins. Public images and GitHub runner registration don’t require one.",
        "레지스트리 도우미는 비공개 레지스트리 로그인 저장용 선택 항목입니다. 공개 이미지와 GitHub 러너 등록에는 필요 없습니다.");
    let helper_color = if s.helper == HelperStatus::MissingConfigured {
        tok::accent(0, true)
    } else {
        t.text
    };
    body.child(line(
        runtime_name,
        &format!("{}  ·  {running}", installed(status.installed)),
        t,
    ))
    .child(line("Docker CLI", installed(facts.docker_cli), t))
    .child(line(&format!("docker --context {context} info"), engine, t))
    .child(
        text(if s.install.compose && !s.install.tools.compose && facts.readiness(s.runtime) == Readiness::Ready {
            s.tr("Verify docker compose version on this Mac or turn off Compose if your CI does not use it.",
                "이 Mac에서 docker compose version 을 확인하세요. CI에서 사용하지 않으면 선택을 해제하세요.")
        } else {guidance(s, facts)})
            .font(type_::BODY)
            .color(t.text)
            .wrap(),
    )
    .child(label(&host))
    .child(row().center_y().gap(10.)
        .child(button("use-compose", if s.install.compose {
            s.tr("☑  My CI uses Docker Compose", "☑  CI에서 Docker Compose 사용")
        } else { s.tr("☐  My CI uses Docker Compose", "☐  CI에서 Docker Compose 사용") }, t, |u,_| {
            if !u.busy { u.install.compose = !u.install.compose; u.install.selected.clear(); }
        }))
        .child(label(compose)))
    .child(label(storage))
    .child(
        text(helper_text(s))
            .font(type_::LABEL)
            .color(helper_color)
            .wrap(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_requires_fresh_selected_engine_but_never_optional_helpers() {
        let mut ui = init_placeholder();
        assert!(!ready(&ui));
        ui.environment = Some(preview::example_report());
        ui.runtime = LinuxRuntime::Colima;
        for helper in [
            HelperStatus::Configured,
            HelperStatus::MissingConfigured,
            HelperStatus::Missing,
            HelperStatus::Unknown,
            HelperStatus::Available,
        ] {
            ui.helper = helper;
            assert!(can_advance(&ui, LinuxRuntime::Colima));
        }
        assert!(!can_advance(&ui, LinuxRuntime::Docker));
        ui.busy = true;
        assert!(!can_advance(&ui, LinuxRuntime::Colima));
        ui.busy = false;
        ui.environment.as_mut().unwrap().runtimes.colima.running = false;
        assert!(!can_advance(&ui, LinuxRuntime::Colima));
        ui.runtime = LinuxRuntime::Docker;
        assert!(!ready(&ui));
    }

    #[test]
    fn guidance_covers_both_languages_and_stale_helper_configuration() {
        let mut ui = init_placeholder();
        ui.helper = HelperStatus::MissingConfigured;
        for korean in [false, true] {
            ui.korean = korean;
            assert!(helper_text(&ui).contains(if korean { "공개" } else { "public pulls" }));
            assert!(helper_text(&ui).contains("credHelpers"));
            let mut facts = Runtimes::default();
            assert!(guidance(&ui, facts).contains("brew install colima docker"));
            facts.colima.installed = true;
            assert!(guidance(&ui, facts).contains("docker --version"));
            facts.docker_cli = true;
            assert!(guidance(&ui, facts).contains("colima start --activate=false"));
            facts.colima.running = true;
            assert!(guidance(&ui, facts).contains("docker context ls"));
            ui.runtime = LinuxRuntime::Docker;
            assert!(guidance(&ui, facts).contains("docker.com"));
            ui.runtime = LinuxRuntime::Colima;
        }
    }
}
