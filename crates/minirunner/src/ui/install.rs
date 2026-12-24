use super::*;
use minirunner_host::tools::{open_terminal, Package, Tools};

#[derive(Default)]
pub(super) struct Selection {
    pub review: bool,
    network: bool,
    pub compose: bool,
    pub tools: Tools,
    pub selected: Vec<Package>,
}

fn offered(ui: &Ui, pkg: Package) -> bool {
    if ui.install.network != (pkg == Package::Tailscale) {
        return false;
    }
    ui.environment.as_ref().is_some_and(|report| {
        pkg.offered(
            ui.runtime,
            report.runtimes,
            ui.install.tools,
            ui.install.compose,
            ui.helper,
        )
    })
}

fn plan(ui: &Ui) -> Vec<Package> {
    if !ui.install.review || ui.busy || !ui.install.tools.brew || ui.step != 1 {
        return vec![];
    }
    Package::ALL
        .into_iter()
        .filter(|p| ui.install.selected.contains(p) && offered(ui, *p))
        .collect()
}

fn launch(ui: &mut Ui) {
    let packages = plan(ui);
    if packages.is_empty() {
        return;
    }
    // Re-probe immediately before dispatch. Never silently substitute a new plan.
    prerequisites::probe(ui, move |ui| {
        ui.install.selected = packages.clone();
        if plan(ui) == packages {
            send_to_terminal(ui, packages);
        } else {
            ui.install.selected.clear();
            ui.message = ui
                .tr(
                    "Tool availability changed. Review the list again.",
                    "도구 상태가 변경되었습니다. 목록을 다시 확인하세요.",
                )
                .into();
        }
    });
}

fn send_to_terminal(ui: &mut Ui, packages: Vec<Package>) {
    let Some(handle) = ui.handle.clone() else {
        return;
    };
    ui.busy = true;
    ui.message.clear();
    ui.install.selected.clear();
    std::thread::spawn(move || {
        let opened = open_terminal(&packages);
        handle.update(move |ui,_| {
            ui.busy = false;
            ui.message = if opened {
                ui.tr("Wait for Homebrew to finish in Terminal, then select Recheck. No settings were changed by MiniRunner.",
                    "터미널에서 Homebrew 작업이 끝나면 다시 검사하세요. MiniRunner는 설정을 변경하지 않습니다.")
            } else {
                ui.tr("Could not open Terminal. Check Automation permissions or run the displayed commands manually.",
                    "터미널을 열 수 없습니다. 자동화 권한을 확인하거나 표시된 명령을 직접 실행하세요.")
            }.into();
        });
    });
}

pub(super) fn view(s: &Ui, t: tok::Theme) -> El {
    let note = |value: &str| {
        text(value)
            .font(type_::LABEL)
            .color(t.text_secondary)
            .wrap()
    };
    let mut page = col()
        .w_full()
        .h_full()
        .px(space::S6)
        .py(space::S6)
        .gap(12.)
        .child(
            text(s.tr("Review tools for this Mac", "이 Mac의 도구 확인"))
                .font(TextStyle::new(25., 650.))
                .color(t.text),
        );
    if s.busy {
        return page.child(note(s.tr("Working…", "처리 중…")));
    }
    let tools = s.install.tools;
    page = page.child(button(
        "network-tools",
        if s.install.network {
            s.tr("CI tools", "CI 도구")
        } else {
            s.tr("Optional private access", "선택 사항 · 비공개 접속")
        },
        t,
        |ui, _| {
            ui.install.network = !ui.install.network;
            ui.install.selected.clear();
            ui.message.clear();
        },
    ));
    if s.install.network {
        page = page.child(note(s.tr("Optional for private resources only. Local runners and standard GitHub Actions work without these tools.",
                "비공개 네트워크에 접속할 때만 필요합니다. 로컬 러너와 일반 GitHub Actions에는 필요하지 않습니다.")))
            .child(line("Tailscale", if tools.tailscale {s.tr("App or CLI detected", "앱 또는 CLI 감지됨")} else {s.tr("Not detected","미감지")}, t))
            .child(note(s.tr("https://tailscale.com/download/mac · Use only one macOS variant. Sign-in and VPN approval are separate. MiniRunner does not check or change the connection.",
                "https://tailscale.com/download/mac · macOS 버전은 하나만 설치하세요. 로그인과 VPN 승인은 별도입니다. MiniRunner는 연결을 확인하거나 변경하지 않습니다.")))
            .child(note(s.tr("TailRemote is optional browser desktop control, not a status widget. Only if you want remote control, review the host download and permissions at https://tailremote.com/download.",
                "TailRemote는 브라우저 원격 제어 도구이며 상태 위젯이 아닙니다. 원격 제어가 필요한 경우에만 https://tailremote.com/download 에서 호스트 앱과 권한을 검토하세요.")));
    } else {
        page = page.child(note(s.tr(
        "Compose runs multi-service jobs. Buildx is optional for image builds. Host tools are not added to CI containers.",
        "Compose는 여러 서비스를 실행하고, 선택 도구 Buildx는 이미지를 빌드합니다. Mac의 도구는 CI 컨테이너에 자동으로 포함되지 않습니다.")));
        let status = |available, installed| {
            if available {
                s.tr("Available", "사용 가능")
            } else if installed {
                s.tr(
                    "Installed, CLI cannot find it",
                    "설치됨 · CLI에서 찾을 수 없음",
                )
            } else {
                s.tr("Not detected", "미확인")
            }
        };
        page = page.child(note(&format!(
            "docker compose version  ·  {}       docker buildx version  ·  {}",
            status(tools.compose, tools.compose_installed),
            status(tools.buildx, tools.buildx_installed)
        )));
        if (tools.compose_installed && !tools.compose) || (tools.buildx_installed && !tools.buildx)
        {
            page = page.child(note(s.tr("Check Docker CLI plugin discovery. See brew info docker-compose or brew info docker-buildx for your installation.",
            "Docker CLI 플러그인 경로를 확인하세요. brew info docker-compose 또는 brew info docker-buildx 를 참고하세요.")));
        }
    }
    if !tools.brew {
        page = page.child(note(s.tr("Homebrew not detected. Follow https://brew.sh manually, verify brew --version, then recheck. MiniRunner never installs Homebrew.",
            "Homebrew를 찾을 수 없습니다. https://brew.sh 에서 직접 설치하고 brew --version 확인 후 다시 검사하세요. MiniRunner는 Homebrew를 설치하지 않습니다.")));
    }
    let mut count = 0;
    for package in Package::ALL.into_iter().filter(|p| offered(s, *p)) {
        count += 1;
        let selected = s.install.selected.contains(&package);
        let mut item = row()
            .center_y()
            .gap(12.)
            .px(12.)
            .py(8.)
            .fill(t.card)
            .radius(radius::MD);
        if tools.brew {
            item = item.child(button(
                package.name(),
                if selected {
                    s.tr("☑ Selected", "☑ 선택됨")
                } else {
                    s.tr("☐ Select", "☐ 선택")
                },
                t,
                move |ui, _| {
                    if ui.busy || !offered(ui, package) {
                        return;
                    }
                    ui.message.clear();
                    let chosen = &mut ui.install.selected;
                    if chosen.contains(&package) {
                        chosen.retain(|p| *p != package);
                    } else {
                        chosen.push(package);
                    }
                },
            ));
        }
        page = page.child(
            item.child(
                col()
                    .gap(4.)
                    .child(
                        text(format!("{}   ·   {}", package.name(), package.command()))
                            .font(type_::LABEL)
                            .color(t.text),
                    )
                    .child(note(package.source())),
            ),
        );
    }
    if count == 0 {
        page = page.child(note(s.tr(
            "No additional packages to install for this selection.",
            "현재 선택에서 추가 설치할 패키지가 없습니다.",
        )));
    } else if tools.brew {
        page = page.child(note(s.tr("Select only the missing tools you want. Install opens Terminal and runs the checked Homebrew commands in order, including dependencies. macOS may ask for permission.",
            "필요한 도구만 선택하세요. 설치를 누르면 터미널에서 선택한 Homebrew 명령을 순서대로 실행하며 의존성도 설치됩니다. macOS가 권한을 요청할 수 있습니다.")));
    }
    if !s.message.is_empty() {
        page = page.child(note(&s.message));
    }
    let mut buttons = row()
        .gap(10.)
        .child(button("tools-back", s.tr("Back", "이전"), t, |ui, _| {
            ui.install.review = false;
            ui.install.network = false;
            ui.install.selected.clear();
            ui.message.clear();
        }))
        .child(button(
            "tools-check",
            s.tr("Recheck", "다시 검사"),
            t,
            |ui, _| prerequisites::check(ui, false),
        ));
    if !plan(s).is_empty() {
        buttons = buttons.child(button(
            "tools-install",
            s.tr(
                "Install selected in Terminal",
                "선택한 도구를 터미널에서 설치",
            ),
            t,
            |ui, _| launch(ui),
        ));
    }
    page.child(buttons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_access_is_opt_in_and_never_gates_setup() {
        let mut ui = init_placeholder();
        ui.environment = Some(preview::example_report());
        ui.install.review = true;
        ui.install.tools.brew = true;
        ui.install.selected = vec![Package::Tailscale];
        assert!(plan(&ui).is_empty());
        assert!(prerequisites::ready(&ui));
        ui.install.network = true;
        assert_eq!(plan(&ui), [Package::Tailscale]);
        assert_eq!(
            Package::Tailscale.command(),
            "brew install --cask tailscale-app"
        );
        ui.install.tools.tailscale = true;
        assert!(plan(&ui).is_empty());
        assert!(prerequisites::ready(&ui));
    }

    #[test]
    fn compose_is_opt_in_and_cannot_be_installed_when_unselected() {
        let mut ui = init_placeholder();
        ui.environment = Some(preview::example_report());
        ui.install.review = true;
        ui.install.tools.brew = true;
        ui.install.selected = vec![Package::Compose, Package::Colima, Package::Docker];
        assert!(prerequisites::ready(&ui));
        assert!(plan(&ui).is_empty());
        ui.install.compose = true;
        assert!(!prerequisites::ready(&ui));
        assert_eq!(plan(&ui), vec![Package::Compose]);
        ui.install.tools.compose = true;
        ui.install.tools.compose_installed = true;
        assert!(plan(&ui).is_empty());
        assert!(prerequisites::ready(&ui));
        ui.install.compose = false;
        ui.install.tools.compose = false;
        assert!(prerequisites::ready(&ui));
    }

    #[test]
    fn never_offer_unchecked_other_runtime_or_unknown_registry_packages() {
        let mut ui = init_placeholder();
        ui.environment = Some(preview::example_report());
        ui.environment.as_mut().unwrap().runtimes = Default::default();
        ui.install.review = true;
        ui.install.selected = Package::ALL.to_vec();
        ui.helper = HelperStatus::MissingConfigured;
        assert!(plan(&ui).is_empty()); // Homebrew unavailable
        ui.install.tools.brew = true;
        assert_eq!(
            plan(&ui),
            vec![Package::Colima, Package::Docker, Package::Buildx]
        );
        ui.runtime = LinuxRuntime::OrbStack;
        assert_eq!(plan(&ui), vec![Package::OrbStack]);
        ui.runtime = LinuxRuntime::Docker;
        assert_eq!(plan(&ui), vec![Package::Desktop]);
        ui.install.selected.clear();
        assert!(plan(&ui).is_empty());
        ui.install.selected.push(Package::Desktop);
        ui.busy = true;
        assert!(plan(&ui).is_empty());
        ui.busy = false;
        ui.install.review = false;
        assert!(plan(&ui).is_empty());
    }
}
