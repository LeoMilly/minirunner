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
    let first = !advance
        && ui.environment.is_none()
        && ui
            .snapshot
            .as_ref()
            .is_some_and(|s| !s.config.onboarding_completed);
    probe(ui, move |ui| {
        if first {
            suggest(ui);
        }
        if advance && can_advance(ui, selected) {
            if ui
                .snapshot
                .as_ref()
                .is_some_and(|s| !s.config.onboarding_completed)
            {
                suggest_limits(ui);
            }
            ui.step = 2;
        }
    });
}

fn suggest(ui: &mut Ui) {
    let Some(report) = &ui.environment else {
        return;
    };
    ui.runtime = report.runtimes.recommended();
    suggest_limits(ui);
}

pub(super) fn suggest_limits(ui: &mut Ui) {
    if ui.limits_edited
        || ui
            .snapshot
            .as_ref()
            .is_some_and(|s| s.config.onboarding_completed)
    {
        return;
    }
    let Some(env) = &ui.environment else { return };
    if ui.mode.fixed {
        ui.memory = TextEdit::new(
            env.runtimes
                .status(ui.runtime)
                .fixed_memory_gb(env.available_ram_gb, ui.mode.count)
                .to_string(),
        );
        return;
    }
    let (slots, memory) = env
        .runtimes
        .status(ui.runtime)
        .initial_limits(env.available_ram_gb, ui.github.pool);
    ui.slots = TextEdit::new(slots.to_string());
    ui.memory = TextEdit::new(memory.to_string());
}

fn prepare(ui: &mut Ui, install: bool) {
    if ui.busy || (install && (!ui.wizard || ui.runtime != LinuxRuntime::Colima)) {
        return;
    }
    let runtime = if ui.wizard && ui.step == 1 {
        ui.runtime
    } else if let Some(snap) = ui.snapshot.as_ref().filter(|snap| {
        !ui.wizard && ui.supervisor_running && snap.docker_unavailable && !snap.draining
    }) {
        snap.config.runners.linux_runtime
    } else {
        return;
    };
    let Some(handle) = ui.handle.clone() else {
        return;
    };
    let root = ui.host.cache_root().unwrap_or_else(|_| "/".into());
    let setup = ui.wizard;
    ui.busy = true;
    ui.message = if install {
        ui.tr(
            "Installing Colima and the Docker CLI with Homebrew…",
            "Homebrew로 Colima와 Docker CLI를 설치하고 있습니다…",
        )
    } else {
        ui.tr(
            "Starting the selected engine…",
            "선택한 실행 환경을 시작하고 있습니다…",
        )
    }
    .into();
    if !setup {
        ui.docker_notice.clear();
    }
    std::thread::spawn(move || {
        let result = if install {
            minirunner_host::install_colima(root).and_then(|r| {
                if r.ok {
                    Ok(())
                } else {
                    Err(r.detail)
                }
            })
        } else {
            minirunner_host::env::start_runtime(runtime, root)
        };
        handle.update(move |ui, _| {
            ui.busy = false;
            if setup {
                probe(ui, move |ui| {
                    if let Err(message) = result {
                        ui.message = message;
                    }
                });
            } else {
                ui.message.clear();
                if let Err(message) = result {
                    ui.docker_notice = message;
                }
            }
        });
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
        ui.install.selected.clear();
        ui.message.clear();
        suggest_limits(ui);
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
        (LinuxRuntime::OrbStack, MissingRuntime) =>
            s.tr("Install OrbStack and open it once, then recheck. It includes the Docker CLI.",
                 "OrbStack을 설치하고 한 번 연 뒤 다시 검사하세요. Docker CLI도 함께 설치됩니다."),
        (LinuxRuntime::OrbStack, MissingCli) =>
            s.tr("Open OrbStack to set up the Docker CLI, then check docker --version.",
                 "OrbStack을 열어 Docker CLI를 설정하고 docker --version 으로 확인하세요."),
        (LinuxRuntime::OrbStack, Stopped) =>
            s.tr("OrbStack may set itself as the default Docker context when it opens.",
                 "OrbStack을 열면 Docker 기본 컨텍스트가 OrbStack으로 바뀔 수 있습니다."),
        (LinuxRuntime::OrbStack, Unreachable) =>
            s.tr("Check docker --context orbstack info. Restarting interrupts every OrbStack container. Wait for jobs to finish first.",
                 "docker --context orbstack info로 확인하세요. 재시작하면 OrbStack의 모든 컨테이너가 중단되므로 다른 작업이 끝난 뒤 실행하세요."),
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
            s.tr("Run colima start --activate=false in Terminal. Verify with docker --context colima info, then recheck.",
                 "터미널에서 colima start --activate=false 를 실행하고 docker --context colima info 확인 후 다시 검사하세요."),
        (LinuxRuntime::Docker, Stopped) =>
            s.tr("Open Docker Desktop, wait for its engine to start, then recheck.",
                 "Docker Desktop을 열고 엔진이 시작되면 다시 검사하세요."),
        (LinuxRuntime::Colima, Unreachable) =>
            s.tr("Colima reports running but Docker is unreachable. Check docker context ls. Restarting stops all Colima containers, so wait for other jobs to finish first.",
                 "Colima는 실행 중으로 표시되지만 Docker가 응답하지 않습니다. docker context ls를 확인하세요. 재시작하면 모든 Colima 컨테이너가 중단되므로 다른 작업이 끝난 뒤 실행하세요."),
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
    let mut page = col().gap(16.).child(text(s.tr(
        "Choose where to run Linux jobs. MiniRunner uses only the selected Docker context.",
        "Linux 작업을 실행할 환경을 선택하세요. MiniRunner는 선택한 Docker 컨텍스트만 사용합니다."
    )).font(TextStyle::new(14.,420.).lh(22.)).color(t.text_secondary).wrap());
    let Some(report) = &s.environment else {
        return page.child(panel(t).child(heading(
            t,
            s.tr("Checking this Mac…", "이 Mac을 확인하고 있습니다…"),
        )));
    };
    let facts = report.runtimes;
    let mut engines = col()
        .gap(9.)
        .role("radiogroup")
        .label(s.tr("Container engine", "실행 환경"));
    for runtime in LinuxRuntime::ALL {
        let name = runtime.display_name();
        let (key, mark, c) = match runtime {
            LinuxRuntime::Colima => ("select-colima", visual::LAYERS, t.indicator),
            LinuxRuntime::OrbStack => {
                ("select-orbstack", visual::ORBIT, ink(t, 0xc6a6ff, 0x7543c0))
            }
            LinuxRuntime::Docker => ("select-desktop", visual::CUBE, ink(t, 0x73caff, 0x107ac2)),
        };
        let selected = runtime == s.runtime;
        let status = match facts.readiness(runtime) {
            Readiness::Ready => s.tr("Ready", "사용 가능"),
            Readiness::MissingRuntime => s.tr("Not installed", "미설치"),
            Readiness::MissingCli => s.tr("Docker CLI missing", "Docker CLI 필요"),
            Readiness::Stopped => s.tr("Stopped", "중지됨"),
            Readiness::Unreachable => s.tr("Cannot connect", "연결 실패"),
        };
        let mut radio = row().size(19., 19.).center().radius(10.).border(
            if selected { 5. } else { 1.5 },
            if selected { brand() } else { t.control_off },
        );
        if selected {
            radio = radio.fill(rune::Color::WHITE);
        }
        let mut name_row = row().gap(10.).center_y().child(heading(t, name));
        if facts.recommended() == runtime && facts.readiness(runtime) == Readiness::Ready {
            name_row = name_row.child(
                row()
                    .h(21.)
                    .px(8.)
                    .center()
                    .radius(6.)
                    .fill(t.indicator.alpha(0.11))
                    .child(
                        text(s.tr("Recommended", "추천"))
                            .font(TextStyle::new(11., 600.))
                            .color(t.indicator),
                    ),
            );
        }
        let state = if facts.readiness(runtime) == Readiness::Ready {
            visual::good(t)
        } else {
            t.text_secondary
        };
        engines = engines.child(
            row()
                .key(key)
                .role("radio")
                .checked(selected)
                .label(name)
                .focusable(true)
                .center_y()
                .gap(14.)
                .px(17.)
                .py(10.)
                .radius(12.)
                .fill(if selected {
                    ink(t, 0x1a2238, 0xf0f5ff)
                } else {
                    t.card
                })
                .border(
                    if selected { 1.6 } else { 1. },
                    if selected {
                        ink(t, 0x7196ff, 0x5378f7)
                    } else {
                        t.card_border
                    },
                )
                .shadow(1., 3., t.shadow)
                .motion(tok::motion::SNAPPY)
                .hover(t.hover)
                .press(t.press)
                .on_press(move |ui: &mut Ui, _: &mut Tx| select(ui, runtime))
                .child(
                    row()
                        .size(40., 40.)
                        .center()
                        .radius(12.)
                        .fill(c.alpha(0.12))
                        .child(icon(mark, 23., c)),
                )
                .child(
                    col()
                        .grow(1.)
                        .gap(4.)
                        .child(name_row)
                        .child(visual::status(status, state)),
                )
                .child(radio),
        );
    }
    page = page.child(engines);
    let readiness = facts.readiness(s.runtime);
    if readiness != Readiness::Ready && !s.busy {
        let mut fix = col().gap(10.);
        if readiness == Readiness::Stopped {
            if s.runtime == LinuxRuntime::OrbStack {
                fix = fix.child(caption(t, guidance(s, facts)));
            }
            let label = start_label(s, s.runtime);
            fix = fix.child(row().child(primary("start-runtime", label, |u, _| prepare(u, false))));
        } else if s.runtime == LinuxRuntime::Colima
            && s.install.tools.brew
            && matches!(readiness, Readiness::MissingCli | Readiness::MissingRuntime)
        {
            fix = fix.child(caption(t,s.tr(
                "Homebrew will run brew install colima docker, then start Colima with --activate=false.",
                "Homebrew로 brew install colima docker를 실행한 뒤 --activate=false 옵션으로 Colima를 시작합니다.")))
                .child(row().child(primary("install-runtime",s.tr("Install and start Colima","Colima 설치 및 시작"),|u,_|prepare(u,true))));
        } else {
            fix = fix.child(caption(t, guidance(s, facts)));
            if readiness == Readiness::Unreachable {
                if let Some(action) = recovery_button(s, t, s.runtime) {
                    fix = fix.child(row().child(action));
                }
            }
            let link = match (s.runtime, readiness) {
                (LinuxRuntime::Colima, Readiness::MissingRuntime | Readiness::MissingCli) => {
                    Some((
                        "homebrew",
                        s.tr("Get Homebrew", "Homebrew 설치 안내"),
                        "https://brew.sh/",
                    ))
                }
                (LinuxRuntime::OrbStack, Readiness::MissingRuntime) => Some((
                    "get-orbstack",
                    s.tr("Download OrbStack", "OrbStack 다운로드"),
                    "https://orbstack.dev/download",
                )),
                (LinuxRuntime::Docker, Readiness::MissingRuntime) => Some((
                    "docker-desktop",
                    s.tr("Get Docker Desktop", "Docker Desktop 다운로드"),
                    "https://www.docker.com/products/docker-desktop/",
                )),
                _ => None,
            };
            if let Some((key, label, url)) = link {
                let mut actions = row().gap(12.);
                if s.runtime == LinuxRuntime::OrbStack && s.install.tools.brew {
                    actions = actions.child(primary(
                        "install-orbstack",
                        s.tr("Review Homebrew install", "Homebrew 설치 확인"),
                        |u, _| {
                            u.install.review = true;
                            u.message.clear();
                        },
                    ));
                }
                fix =
                    fix.child(
                        actions.child(subtle(key, visual::OPEN, label, t, move |u, tx| {
                            if tx.open_url_redacted(url).is_err() {
                                u.message = format!("{} {url}", u.tr("Open", "브라우저에서 열기"));
                            }
                        })),
                    );
            }
        }
        page = page.child(fix);
    }
    if s.helper == HelperStatus::MissingConfigured
        || (s.install.compose && !s.install.tools.compose)
    {
        page = page.child(caption(
            t,
            if s.helper == HelperStatus::MissingConfigured {
                helper_text(s)
            } else {
                s.tr(
                    "Check Docker Compose under Tools and diagnostics.",
                    "도구 및 진단에서 Docker Compose를 확인하세요.",
                )
            },
        ));
    }
    if readiness == Readiness::Ready && !s.show_tools {
        let floor = s
            .snapshot
            .as_ref()
            .map_or(12, |v| v.config.cache.disk_hard_floor_gb);
        let disk = if report.disk_total_gb > 0. {
            format!("{:.1} GB", report.disk_free_gb)
        } else {
            "—".into()
        };
        let memory = format!("{:.1} GB", report.available_ram_gb);
        let info = |mark: &str, label: &str, value: &str| {
            row()
                .center_y()
                .gap(7.)
                .child(icon(mark, 16., t.text_secondary))
                .child(
                    text(label)
                        .font(TextStyle::new(12.5, 450.))
                        .color(t.text_secondary),
                )
                .child(text(value).font(TextStyle::new(12.5, 580.)).color(t.text))
        };
        let mut facts_row = row().gap(18.).px(6.).child(info(
            visual::RAM,
            s.tr("Available memory", "여유 메모리"),
            &memory,
        ));
        if let Some(gb) = facts.status(s.runtime).vm_memory_gb() {
            facts_row = facts_row.child(info(
                visual::CUBE,
                s.tr("VM", "가상 머신"),
                &format!("{gb:.1} GB"),
            ));
        }
        page = page.child(facts_row.child(info(
            visual::DISK,
            s.tr("Disk free", "디스크 여유"),
            &disk,
        )));
        if report.disk_total_gb > 0. && report.disk_free_gb < floor as f64 {
            let message = if s.korean {
                format!("여유 공간이 {floor} GB 이상일 때만 새 작업을 실행합니다.")
            } else {
                format!("Free at least {floor} GB of disk space before running jobs.")
            };
            page = page.child(visual::hint(t, visual::ALERT, &message));
        }
    }
    if !s.busy {
        page = page.child(
            row()
                .gap(10.)
                .child(subtle(
                    "more-tools",
                    visual::TOOLS,
                    if s.show_tools {
                        s.tr("Hide details", "세부 정보 닫기")
                    } else {
                        s.tr("Tools and diagnostics", "도구 및 진단")
                    },
                    t,
                    |u, _| u.show_tools = !u.show_tools,
                ))
                .child(row().grow(1.))
                .child(subtle(
                    "recheck",
                    visual::REFRESH,
                    s.tr("Recheck", "다시 검사"),
                    t,
                    |u, _| check(u, false),
                )),
        );
        if s.show_tools {
            page = page.child(diagnostics(s, t));
        }
    }
    page
}

fn start_label(s: &Ui, runtime: LinuxRuntime) -> &'static str {
    match runtime {
        LinuxRuntime::Colima => s.tr("Start Colima", "Colima 시작"),
        LinuxRuntime::OrbStack => s.tr("Open OrbStack", "OrbStack 열기"),
        LinuxRuntime::Docker => s.tr("Open Docker Desktop", "Docker Desktop 열기"),
    }
}

pub(super) fn retry_panel(s: &Ui, snap: &Snapshot, t: tok::Theme) -> El {
    let runtime = snap.config.runners.linux_runtime;
    let name = runtime.display_name();
    let message = if s.korean {
        format!("{name} 연결을 자동으로 다시 확인합니다. 연결될 때까지 새 Linux 러너를 만들지 않습니다.")
    } else {
        format!(
            "Retrying the connection to {name}. New Linux runners will wait until Docker responds."
        )
    };
    let mut body =
        panel(t)
            .key("docker-retry")
            .gap(7.)
            .child(visual::hint(t, visual::ALERT, &message));
    if !s.docker_notice.is_empty() {
        body = body.child(caption(t, &s.docker_notice));
    }
    if s.busy {
        return body;
    }
    let mut actions = row().gap(12.).center_y().child(button(
        "start-saved-runtime",
        start_label(s, runtime),
        t,
        |u, _| prepare(u, false),
    ));
    if let Some(action) = recovery_button(s, t, runtime) {
        body = body.child(caption(t, s.tr(
            "Restarting stops all containers on this engine. Wait for other jobs to finish first.",
            "재시작하면 이 환경의 모든 컨테이너가 중단됩니다. 다른 작업이 끝난 뒤 실행하세요.",
        )));
        actions = actions.child(action);
    }
    body.child(actions)
}

fn recovery_button(s: &Ui, t: tok::Theme, runtime: LinuxRuntime) -> Option<El> {
    use minirunner_host::env::{COLIMA_RECOVERY, ORBSTACK_RECOVERY};
    let (key, command) = match runtime {
        LinuxRuntime::Colima => ("copy-colima-recovery", COLIMA_RECOVERY),
        LinuxRuntime::OrbStack => ("copy-orbstack-recovery", ORBSTACK_RECOVERY),
        LinuxRuntime::Docker => return None,
    };
    Some(subtle(
        key,
        visual::COPY,
        s.tr("Copy restart command", "재시작 명령 복사"),
        t,
        move |u, tx| {
            tx.copy(command.to_owned());
            let message = u.tr(
                "Copied. Run in Terminal after other jobs finish.",
                "복사했습니다. 다른 작업이 끝난 뒤 터미널에서 실행하세요.",
            );
            if u.wizard {
                u.message = message.into();
            } else {
                u.docker_notice = message.into();
            }
        },
    ))
}

fn diagnostics(s: &Ui, t: tok::Theme) -> El {
    let label = |v: &str| text(v).font(type_::LABEL).color(t.text_secondary).wrap();
    let mut controls = row().gap(10.);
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
            ));
    }
    let body = col()
        .w_full()
        .gap(8.)
        .child(controls)
        .child(label(match s.runtime {
            LinuxRuntime::Colima => s.tr(
                "Colima runs the Linux VM. MiniRunner still needs the Docker CLI to manage containers.",
                "Colima는 Linux 가상 머신을 실행합니다. 컨테이너 관리에는 Docker CLI도 필요합니다.",
            ),
            LinuxRuntime::OrbStack => s.tr(
                "OrbStack includes the Docker CLI and engine. Check with docker --context orbstack info.",
                "OrbStack에는 Docker CLI와 엔진이 포함됩니다. docker --context orbstack info로 확인하세요.",
            ),
            LinuxRuntime::Docker => s.tr(
                "Docker Desktop includes the Docker CLI and engine.",
                "Docker Desktop에는 Docker CLI와 엔진이 포함됩니다.",
            ),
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
    let runtime_name = s.runtime.display_name();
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
            ui.runtime = LinuxRuntime::OrbStack;
            assert!(guidance(&ui, facts).contains("OrbStack"));
            facts.orbstack = facts.colima;
            assert!(guidance(&ui, facts).contains("docker --context orbstack info"));
            ui.runtime = LinuxRuntime::Docker;
            assert!(guidance(&ui, facts).contains("docker.com"));
            ui.runtime = LinuxRuntime::Colima;
        }
    }
}
