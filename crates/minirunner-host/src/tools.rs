//! Read-only checks and an allowlist for the wizard's explicit Terminal action.
use crate::env::{command_succeeds, installed_app, HelperStatus};
use minirunner_core::{config::LinuxRuntime, connect::Runtimes, runner::resolve_tool};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Default, Debug)]
pub struct Tools {
    pub tailscale: bool,
    pub brew: bool,
    pub compose: bool,
    pub buildx: bool,
    pub compose_installed: bool,
    pub buildx_installed: bool,
}

impl Tools {
    pub fn detect(cli: bool) -> Self {
        let mut tools = Self::probe(cli, command_succeeds);
        // No VPN commands, account lookups, peer discovery or connection tests.
        tools.tailscale = ["tailscale", "tailscaled"]
            .iter()
            .any(|name| std::path::Path::new(&resolve_tool(name)).is_absolute())
            || installed_app(
                "Tailscale.app",
                "Tailscale",
                r#"kMDItemCFBundleIdentifier == "io.tailscale.ipn.*""#,
            );
        tools
    }

    fn probe(cli: bool, check: impl Fn(&str, &[&str]) -> bool) -> Self {
        let brew = resolve_tool("brew");
        let docker = resolve_tool("docker");
        let available = check(&brew, &["--version"]);
        let compose = cli && check(&docker, &["compose", "version"]);
        let buildx = cli && check(&docker, &["buildx", "version"]);
        let installed = |name| available && check(&brew, &["list", "--formula", name]);
        Self {
            tailscale: false,
            brew: available,
            compose,
            buildx,
            compose_installed: compose || installed("docker-compose"),
            buildx_installed: buildx || installed("docker-buildx"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    Colima,
    OrbStack,
    Docker,
    Desktop,
    Compose,
    Buildx,
    Keychain,
    Tailscale,
}

impl Package {
    pub const ALL: [Self; 8] = [
        Self::Colima,
        Self::OrbStack,
        Self::Docker,
        Self::Desktop,
        Self::Compose,
        Self::Buildx,
        Self::Keychain,
        Self::Tailscale,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Tailscale => "Tailscale (macOS)",
            Self::Colima => "Colima",
            Self::OrbStack => "OrbStack",
            Self::Docker => "Docker CLI",
            Self::Desktop => "Docker Desktop",
            Self::Compose => "Docker Compose",
            Self::Buildx => "Docker Buildx",
            Self::Keychain => "Docker Credential Helper (macOS Keychain)",
        }
    }

    pub fn source(self) -> &'static str {
        match self {
            Self::Tailscale => "https://formulae.brew.sh/cask/tailscale-app",
            Self::Colima => "https://formulae.brew.sh/formula/colima",
            Self::OrbStack => "https://formulae.brew.sh/cask/orbstack",
            Self::Docker => "https://formulae.brew.sh/formula/docker",
            Self::Desktop => "https://formulae.brew.sh/cask/docker-desktop",
            Self::Compose => "https://formulae.brew.sh/formula/docker-compose",
            Self::Buildx => "https://formulae.brew.sh/formula/docker-buildx",
            Self::Keychain => "https://formulae.brew.sh/formula/docker-credential-helper",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::Tailscale => "brew install --cask tailscale-app",
            Self::Colima => "brew install colima",
            Self::OrbStack => "brew install --cask orbstack",
            Self::Docker => "brew install docker",
            Self::Desktop => "brew install --cask docker-desktop",
            Self::Compose => "brew install docker-compose",
            Self::Buildx => "brew install docker-buildx",
            Self::Keychain => "brew install docker-credential-helper",
        }
    }

    pub fn offered(
        self,
        runtime: LinuxRuntime,
        facts: Runtimes,
        tools: Tools,
        wants_compose: bool,
        helper: HelperStatus,
    ) -> bool {
        // Both Mac apps bundle the CLI and plugins. Recheck after first launch.
        if self != Self::Tailscale && !facts.status(runtime).installed {
            match runtime {
                LinuxRuntime::OrbStack => return self == Self::OrbStack,
                LinuxRuntime::Docker => return self == Self::Desktop,
                LinuxRuntime::Colima => {}
            }
        }
        match self {
            Self::Colima => runtime == LinuxRuntime::Colima && !facts.colima.installed,
            Self::Docker => !facts.docker_cli,
            Self::Desktop | Self::OrbStack => false,
            Self::Tailscale => !tools.tailscale,
            Self::Compose => wants_compose && !tools.compose_installed,
            Self::Buildx => !tools.buildx_installed,
            // Do not guess which binary a configured registry requires.
            Self::Keychain => helper == HelperStatus::Missing,
        }
    }
}

// The program is constant. The only script argument is composed exclusively
// of allowlisted commands, never a path, config value or text field.
const TERMINAL: &str = r#"on run argv
    tell application id "com.apple.Terminal"
        activate
        do script (item 1 of argv)
    end tell
end run"#;

pub fn open_terminal(packages: &[Package]) -> bool {
    dispatch(packages, |command| {
        Command::new("/usr/bin/osascript")
            .args(["-e", TERMINAL, command])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn dispatch(packages: &[Package], send: impl FnOnce(&str) -> bool) -> bool {
    if packages.is_empty() {
        return false;
    }
    let commands = packages.iter().map(|p| p.command()).collect::<Vec<_>>();
    let line = commands.join(" && ");
    send(&format!("(export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK=1; {line})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_terminal_receives_only_fixed_selections_in_order() {
        assert!(!dispatch(&[], |_| panic!("unexpected Terminal launch")));
        assert!(dispatch(&[Package::Colima, Package::Compose], |s| {
            assert!(s.ends_with("; brew install colima && brew install docker-compose)"));
            assert_eq!(s.matches("brew install").count(), 2);
            assert!(!s.contains("context") && !s.contains("login"));
            true
        }));
        assert!(!dispatch(&[Package::Desktop], |s| {
            assert!(s.ends_with("; brew install --cask docker-desktop)"));
            false
        }));
        for pkg in Package::ALL {
            assert!(pkg.source().starts_with("https://formulae.brew.sh/"));
            assert!(pkg
                .source()
                .ends_with(pkg.command().split_whitespace().last().unwrap()));
        }
    }

    #[test]
    fn installing_orbstack_only_requests_the_bundle() {
        let packages = Package::ALL
            .into_iter()
            .filter(|p| {
                p.offered(
                    LinuxRuntime::OrbStack,
                    Runtimes::default(),
                    Tools {
                        tailscale: true,
                        ..Default::default()
                    },
                    true,
                    HelperStatus::Missing,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(packages, [Package::OrbStack]);
        assert!(dispatch(&packages, |s| s
            .ends_with("; brew install --cask orbstack)")));
    }

    #[test]
    fn brew_formula_alone_is_not_a_working_cli_plugin() {
        let probe = Tools::probe(true, |_, args| {
            assert!(!args.contains(&"install"));
            args == ["--version"] || args == ["list", "--formula", "docker-compose"]
        });
        assert!(probe.compose_installed && !probe.compose);
        assert!(!Package::Compose.offered(
            LinuxRuntime::Colima,
            Runtimes::default(),
            probe,
            true,
            HelperStatus::Missing
        ));
        let tools = Tools::probe(true, |_, args| args == ["compose", "version"]);
        assert!(!tools.brew && tools.compose);
    }
}
