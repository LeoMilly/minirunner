use minirunner_core::app_setup::{device, Owner, Registration, Verified};
mod cleanup;
mod public;
pub(crate) use cleanup::run as cleanup;
use minirunner_core::config::{default_config_path, LinuxRuntime, OsMode};
use minirunner_core::connect::{set_limits, Readiness};
use minirunner_core::fixed;
use minirunner_host::{collect_environment, install_colima, Host};
use std::io::{self, IsTerminal, Write};

pub fn help() {
    println!(
        "MiniRunner · private GitHub Actions on this Mac\n\n  minirunner                       Open the menu bar app\n  minirunner connect               Create a private App or reuse your connection\n  minirunner connect --fixed OWNER/REPO[,OWNER/REPO...] [--count N]\n  minirunner connect --fixed-org LOGIN --group NAME [--count N]\n                                   Register 1–8 fixed runners with GitHub CLI (default 2)\n  minirunner connect --runtime orbstack\n                                   Select Colima, OrbStack or Docker Desktop at setup\n  minirunner connect --help        Organization, routing and shared App options\n  {}\n                                   Create a test workflow or reusable router\n  minirunner install [--runtime colima|orbstack|docker] [--dry-run]\n                                   Install and open the saved engine (first install defaults to Colima)\n  minirunner public-app [--org LOGIN]\n                                   Prepare a public App for multiple accounts\n  minirunner team --org LOGIN      Print a private team App registration link\n  minirunner standby config|on|off Configure the optional Cloudflare Worker signal\n  minirunner cleanup --help        Preview and manage automatic disk cleanup\n  minirunner status                Check this Mac and runner activity\n  minirunner start                 Run the saved configuration\n  minirunner stop                  Stop after active jobs finish\n\nQuick start: minirunner connect, then minirunner init in your private repo.\nUse --pool for single-job routing. --auto enables optional GitHub-hosted overflow (charges may apply).",
        crate::init::USAGE
    );
}

const CONNECT: &str = "minirunner connect --fixed OWNER/REPO[,OWNER/REPO...] [--count N]\n  minirunner connect --fixed-org LOGIN --group NAME [--count N]\n  minirunner connect [--org LOGIN] [--auto | --pool] [--app SLUG_OR_URL]\n  minirunner connect --public-app SLUG_OR_URL\n  minirunner connect --shared\n  Optional for any mode: --runtime colima|orbstack|docker";

fn parse_runtime(name: &str) -> Result<LinuxRuntime, String> {
    LinuxRuntime::ALL
        .into_iter()
        .find(|r| r.as_str() == name)
        .ok_or_else(|| "--runtime expects colima, orbstack or docker.".into())
}

fn confirm(question: &str) -> Result<(), String> {
    print!("{question} [y/N] ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut reply = String::new();
    io::stdin()
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    if matches!(reply.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(
            "Canceled. No runners were enabled. Any approvals made on GitHub remain in place."
                .into(),
        )
    }
}

pub fn connect(args: Vec<String>) -> Result<(), String> {
    let mut fixed = None;
    let mut fixed_org = None;
    let mut group = None;
    let mut count = None;
    let mut requested_runtime = None;
    let mut org = None;
    let mut app = None;
    let mut shared = None;
    let mut use_shared = false;
    let mut automatic = false;
    let mut pool = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{CONNECT}\n\
--runtime selects the Linux engine. Open OrbStack once after installing it with brew install --cask orbstack. MiniRunner uses the selected Docker context for each command.\n\
--fixed uses gh auth login. List trusted private repositories separated by commas. Each gets N registrations. MiniRunner shares N running listeners across this Mac.\n--fixed-org registers N runners in an existing organization group. Choose Selected repositories with public access disabled. Use gh auth refresh -h github.com -s admin:org if needed.\nUse --count N for 1–8 concurrent Linux runners (default 2 on first setup). To resize, pause first and wait for all runners to exit. Omit --count to reuse the saved count. Jobs wait when the Mac is full or offline.\n\
By default, create a private GitHub App owned by your account. Use --org LOGIN for an organization. MiniRunner fills in the GitHub form. Choose Only select repositories, then review access before saving the private key in macOS Keychain. Existing connections are reused.\n\
--pool accepts self-hosted jobs. With --org it can publish the next free runner to MINIRUNNER. GitHub Auto needs Variables read/write. Hosted jobs may be billed.\n\
Use --app to sign in to an existing App owned by you or your organization. Use --public-app only if you trust its publisher with every repository you grant on GitHub. --shared explicitly chooses a bundled team or public App, or prompts for a public App link.");
                return Ok(());
            }
            "--runtime" if requested_runtime.is_none() => {
                requested_runtime = Some(parse_runtime(args.next().ok_or(CONNECT)?)?);
            }
            "--fixed" if fixed.is_none() => {
                fixed = Some(fixed::Selection::parse(args.next().ok_or(CONNECT)?, None)?)
            }
            "--fixed-org" if fixed_org.is_none() => {
                fixed_org = Some(args.next().ok_or(CONNECT)?);
            }
            "--group" if group.is_none() => {
                group = Some(args.next().ok_or(CONNECT)?);
            }
            "--count" if count.is_none() => {
                let n = args
                    .next()
                    .ok_or(CONNECT)?
                    .parse::<u32>()
                    .map_err(|_| "--count requires a whole number between 1 and 8.")?;
                fixed::validate_count(n)?;
                count = Some(n);
            }
            "--shared" if !use_shared => use_shared = true,
            "--public-app" if shared.is_none() => {
                shared = Some(device::App::parse(args.next().ok_or(CONNECT)?)?)
            }
            "--app" if app.is_none() => {
                app = Some(device::App::parse(args.next().ok_or(CONNECT)?)?)
            }
            "--org" if org.is_none() => {
                org = Some(Owner::organization(args.next().ok_or(CONNECT)?)?)
            }
            "--auto" if !automatic && !pool => automatic = true,
            "--pool" if !pool && !automatic => pool = true,
            _ => return Err(CONNECT.into()),
        }
    }
    match (fixed_org, group) {
        (Some(owner), Some(name)) if fixed.is_none() => {
            fixed = Some(fixed::Selection::parse(owner, Some(name))?);
        }
        (None, None) => {}
        _ => return Err(CONNECT.into()),
    }
    if (count.is_some() && fixed.is_none())
        || (shared.is_some() || use_shared) && (app.is_some() || org.is_some() || automatic || pool)
        || (use_shared && shared.is_some())
        || (fixed.is_some()
            && (shared.is_some()
                || use_shared
                || app.is_some()
                || org.is_some()
                || automatic
                || pool))
    {
        return Err(CONNECT.into());
    }
    let host = Host::open()?;
    let snapshot = host.snapshot()?;
    let base = snapshot.config;
    let change_targets =
        base.is_fixed() && fixed.as_ref().is_some_and(|s| !s.matches(&base.github));
    let change_runtime = base.onboarding_completed
        && requested_runtime.is_some_and(|r| r != base.runners.linux_runtime);
    if change_runtime && !(base.is_fixed() && fixed.is_some()) {
        return Err("Pause and review the engine change in the app. For fixed runners, repeat --fixed or --fixed-org with the new --runtime.".into());
    }
    let resize = base.onboarding_completed
        && (change_targets
            || change_runtime
            || count.is_some_and(|n| n != base.runners.max_concurrent));
    if base.onboarding_completed {
        if (fixed.is_some() && !base.is_fixed())
            || use_shared
            || app.is_some()
            || shared.is_some()
            || org.is_some()
            || (automatic && !base.router.github_auto)
            || (pool && base.router.free_pool.is_none())
        {
            return Err("Already connected. Run minirunner connect without flags to reuse the connection, or open Repositories in the app to change it.".into());
        }
        if resize
            && (!snapshot.workers.is_empty()
                || (host.supervisor_running() && !snapshot.manual_pause))
        {
            return Err(
                "Pause MiniRunner and wait for all runners to exit before changing fixed runners."
                    .into(),
            );
        }
        if !resize && host.supervisor_running() {
            println!(
                "The MiniRunner supervisor is already running. Use minirunner status to check it."
            );
            return Ok(());
        }
    }
    if !base.onboarding_completed || resize {
        if !io::stdin().is_terminal() {
            return Err("Runner setup needs an interactive terminal or the MiniRunner app.".into());
        }
        if base.runners.os_mode != OsMode::Linux
            || !base.github.app_id.is_empty()
            || !snapshot.workers.is_empty()
        {
            return Err("Use the MiniRunner app to review the existing setup.".into());
        }
        if use_shared {
            if let Some((owner, profile)) = device::preset() {
                app = Some(device::App::parse(profile)?);
                org = Some(Owner::organization(owner)?);
                pool = true;
            } else if let Some(value) = device::public::preset() {
                shared = Some(device::App::parse(value)?);
            } else {
                shared = Some(public::prompt()?);
            }
        }
        pool |= shared.is_some();
        let mut report = collect_environment(base.cache_root());
        let runtime = requested_runtime.unwrap_or_else(|| {
            if resize {
                base.runners.linux_runtime
            } else {
                report.runtimes.recommended()
            }
        });
        match report.runtimes.readiness(runtime) {
            Readiness::Ready => {}
            Readiness::Stopped => {
                confirm(match runtime {
                    LinuxRuntime::Colima => "Start Colima without changing your Docker context?",
                    LinuxRuntime::OrbStack => {
                        "Open OrbStack? It may set itself as your default Docker context."
                    }
                    LinuxRuntime::Docker => "Open Docker Desktop?",
                })?;
                minirunner_host::env::start_runtime(runtime, base.cache_root())?;
                report = collect_environment(base.cache_root());
            }
            Readiness::MissingRuntime | Readiness::MissingCli
                if runtime == LinuxRuntime::Colima =>
            {
                confirm(
                    "Run brew install colima docker and start Colima without switching contexts?",
                )?;
                let result = install_colima(base.cache_root())?;
                if !result.ok {
                    return Err(result.detail);
                }
                report = result.environment;
            }
            Readiness::MissingRuntime if runtime == LinuxRuntime::OrbStack => {
                confirm("Run brew install --cask orbstack and open OrbStack? It may set itself as your default Docker context.")?;
                minirunner_host::env::install_app(runtime, base.cache_root())?;
                report = collect_environment(base.cache_root());
            }
            _ if runtime == LinuxRuntime::OrbStack => {
                return Err(
                    "Open OrbStack and check docker --context orbstack info before retrying."
                        .into(),
                );
            }
            _ => {
                return Err(
                    "Docker is not ready. Run minirunner status or check the runtime in the app."
                        .into(),
                )
            }
        }
        if report.runtimes.readiness(runtime) != Readiness::Ready {
            return Err("Start the selected Docker engine and try again.".into());
        }
        if let Some(target) = fixed {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let repo = rt.block_on(fixed::inspect_selection(&target))?;
            let count = count.unwrap_or(if resize {
                base.runners.max_concurrent
            } else {
                fixed::DEFAULT_COUNT
            });
            let memory = if resize {
                if !change_targets && !repo.matches(&base.github) {
                    return Err("The approved repositories or group changed. Review the connection in the app.".into());
                }
                base.runners.container_memory_gb
            } else {
                report
                    .runtimes
                    .status(runtime)
                    .fixed_memory_gb(report.available_ram_gb, count)
            };
            if let Some(group) = &repo.group {
                println!("{} / {} · GitHub shares the same runners across these repositories. Files can persist across repositories.",group.owner,group.name);
            } else if repo.repositories.len() > 1 {
                println!(
                    "{} registrations across {} repositories. At most {count} run on this Mac.",
                    repo.registrations(count),
                    repo.repositories.len()
                );
            }
            println!("{} · {} · {} · {memory} GB each\nJobs use runs-on: self-hosted. Credentials stay in Docker volumes. Job files can persist between runs. GitHub CLI will periodically verify private access.", repo.names(), runtime.as_str(), fixed_label(count));
            if let Some(vm) = report
                .runtimes
                .status(runtime)
                .overcommitted_vm_gb(count, memory)
            {
                println!("The combined limit is {} GB. Docker has {vm:.1} GB. Reduce the count or per-runner memory if jobs need the full limit.", count * memory);
            }
            if change_runtime {
                println!("Fixed runners use separate registrations and volumes on each engine. The previous registrations stay offline.");
            }
            if resize && count < base.runners.max_concurrent {
                println!("Surplus registrations will remain offline for reuse.");
            }
            confirm("Trust all listed private repositories and save these runners?")?;
            let saved = rt.block_on(host.enable_fixed(&base, &repo, runtime, count, memory))?;
            if resize {
                println!(
                    "Saved {}. The workflow label stays self-hosted.",
                    fixed_label(count)
                );
                if saved.manual_pause || snapshot.manual_pause {
                    println!("MiniRunner is paused. Resume it in the app when ready.");
                    return Ok(());
                }
                if host.supervisor_running() {
                    return Ok(());
                }
            }
        } else {
            let (slots, memory) = report
                .runtimes
                .status(runtime)
                .initial_limits(report.available_ram_gb, pool);
            let mut config = base.clone();
            config.runners.linux_runtime = runtime;
            set_limits(&mut config.runners, slots, memory);
            if let Some(message) =
                minirunner_core::config::memory_budget_error(&config, report.available_ram_gb, 0.)
            {
                return Err(message);
            }
            let verified = if let Some(shared) = shared {
                public::connect(&shared)?
            } else {
                direct(app, org, pool, automatic)?
            };
            verified.apply(&mut config)?;
            config.onboarding_completed = true;
            println!(
                "Verified repositories\n  {}\n{} · up to {slots} jobs · {memory} GB per job",
                config.github.repositories.join("\n  "),
                runtime.as_str()
            );
            confirm(if verified.device_app().is_some() {
                "Save your GitHub sign-in in macOS Keychain and accept jobs for these repositories?"
            } else {
                "Save the App key in macOS Keychain and accept jobs for these repositories?"
            })?;
            host.enable_app(config, &base, &verified)?;
        }
    }
    if !resize {
        println!("In your private checkout, run minirunner init in a second terminal. Review the file before pushing.");
    }
    start();
    Ok(())
}

fn direct(
    app: Option<device::App>,
    org: Option<Owner>,
    pool: bool,
    automatic: bool,
) -> Result<Verified, String> {
    let reg = Registration {
        free_pool: pool.then(|| minirunner_core::config::FreePool::for_owner(org.is_some())),
        owner: org.unwrap_or(Owner::Personal),
        github_auto: automatic,
    };
    if let Some(app) = &app {
        println!("Use the trusted GitHub App at {}.", app.install_url());
    } else {
        println!("Create a private GitHub App owned by your account or organization. MiniRunner fills in the form. The private key is saved on this Mac only after your review.");
    }
    println!("Choose Only select repositories and select trusted private repositories.\nRepository Administration read/write · Actions and Metadata read.");
    if automatic {
        println!("GitHub Auto adds Variables read/write. The routing check and GitHub-hosted builds may incur charges.");
    }
    if let Some(policy) = reg.free_pool {
        println!("The pool accepts jobs labeled self-hosted. Other self-hosted runners may also take them.");
        if policy.hosted() {
            println!("Adds Variables read/write and Organization Administration read. This Mac updates MINIRUNNER. Set blocking $0 limits in GitHub and Blacksmith. Keep one publisher per repository. Use only trusted private workflows.");
        }
    }
    let mut candidate = if let Some(app) = app {
        confirm("Open GitHub to install or review this App?")?;
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(app.install_url())
            .status();
        confirm("After installation, sign in to this App on GitHub?")?;
        device::login(&app, &reg, &Default::default(), |code| {
            println!(
                "Go to {} and enter {code}. Only authorize the App you just selected.",
                device::VERIFY_URL
            );
            let _ = std::process::Command::new("/usr/bin/open")
                .arg(device::VERIFY_URL)
                .status();
        })?
    } else {
        confirm("Open GitHub to create and install the App?")?;
        minirunner_core::manifest::connect_with_progress(&reg, &Default::default(), |pending| {
            println!("Private App created. Install it on GitHub and return here. If the page closed, reopen {}", pending.url());
        })?
    };
    loop {
        match candidate.discover(&reg) {
            Ok(v) => return Ok(v),
            Err((key, error)) => {
                eprintln!("{error}");
                confirm("Fix the App installation in GitHub, then check it again?")?;
                candidate = key;
            }
        }
    }
}

pub fn public_app(args: Vec<String>) -> Result<(), String> {
    const USAGE:&str="minirunner public-app [--org LOGIN]\nPrint a prefilled public App registration URL. Choose a unique App name, set your homepage, enable Device Flow and keep user tokens expiring.\nminirunner public-app --check SLUG_OR_URL\nCheck public identifiers and permissions, then print the MINIRUNNER_PUBLIC_APP value. Test device sign-in separately.";
    match args.as_slice() {
        [] => println!("{}", device::public::registration(None)?),
        [flag, link] if flag == "--check" => println!("{}", device::public::profile(link)?),
        [flag, owner] if flag == "--org" => {
            println!("{}", device::public::registration(Some(owner))?)
        }
        [arg] if arg == "--help" || arg == "-h" => println!("{USAGE}"),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

pub fn team(args: Vec<String>) -> Result<(), String> {
    const USAGE:&str="minirunner team --org LOGIN\nPrint an organization registration link for the free pool. Review permissions and turn on Enable Device Flow on GitHub.";
    match args.as_slice() {
        [flag, owner] if flag == "--org" => println!("{}", device::team_url(owner)?),
        [arg] if arg == "--help" || arg == "-h" => println!("{USAGE}"),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

pub fn standby(args: Vec<String>) -> Result<(), String> {
    const USAGE:&str="minirunner standby config|on|off\nconfig prints a Wrangler configuration without credentials. Deploy the organization Worker separately. on/off control the Mac signal for the free pool.";
    let enable = match args.as_slice() {
        [arg] if arg == "config" => {
            let cfg = minirunner_core::Config::load_path(&default_config_path())
                .map_err(|e| e.to_string())?;
            println!("{}", minirunner_host::standby_config(&cfg)?);
            return Ok(());
        }
        [arg] if arg == "on" => true,
        [arg] if arg == "off" => false,
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    let host = Host::open()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(host.set_standby(enable))?;
    if enable {
        println!("Heartbeat enabled. A running supervisor and a separately deployed Worker are required. Verify MINIRUNNER_MAC in GitHub.");
    } else {
        println!("Heartbeat disabled locally. Verify that MINIRUNNER_MAC is paused on GitHub before shutting down.");
    }
    Ok(())
}

pub fn install(args: Vec<String>) -> Result<(), String> {
    const USAGE: &str = "minirunner install [--runtime colima|orbstack|docker] [--dry-run]";
    let mut requested = None;
    let mut preview = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--help" | "-h" => {
                println!("{USAGE}\nUses the saved engine or Colima on first install. --runtime does not change an existing connection. --dry-run shows the choice without making changes.\nFor OrbStack, runs brew install --cask orbstack if needed, then opens the app. OrbStack may change your default Docker context.");
                return Ok(());
            }
            "--runtime" if requested.is_none() => {
                requested = Some(parse_runtime(args.next().ok_or(USAGE)?)?);
            }
            "--dry-run" if !preview => preview = true,
            _ => return Err(USAGE.into()),
        }
    }
    let path = default_config_path();
    let first_install = !path.try_exists().map_err(|e| e.to_string())?;
    let mut config = if first_install {
        minirunner_core::Config::default()
    } else {
        minirunner_core::Config::load_path(&path).map_err(|e| e.to_string())?
    };
    let runtime = requested.unwrap_or(config.runners.linux_runtime);
    if preview {
        println!("Selected engine · {}", runtime.display_name());
        return Ok(());
    }
    let cache = config.cache_root();
    if runtime == LinuxRuntime::Colima {
        let result = install_colima(cache)?;
        print!("{}", result.log);
        if !result.ok {
            return Err(result.detail);
        }
        println!("{}", result.detail);
    } else {
        minirunner_host::env::install_app(runtime, cache)?;
        println!("{} is ready.", runtime.display_name());
    }
    // An install can take minutes. Keep any connection created while it ran.
    if first_install && !path.try_exists().map_err(|e| e.to_string())? {
        config.runners.linux_runtime = runtime;
        config.save_to_path(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn fixed_label(count: u32) -> String {
    if count == 1 {
        "1 fixed runner".into()
    } else {
        format!("{count} fixed runners")
    }
}

pub fn status() {
    let config_path = default_config_path();
    let root = minirunner_core::config::Config::load_or_default(&config_path)
        .map(|config| config.cache_root())
        .unwrap_or_else(|_| config_path.clone());
    let host = match Host::open() {
        Ok(host) => host,
        Err(err) => {
            eprintln!("Cannot read MiniRunner settings. {err}");
            return;
        }
    };
    if let Ok(snapshot) = host.snapshot() {
        let cfg = &snapshot.config;
        if !cfg.onboarding_completed {
            println!("Connect a trusted private repository with minirunner connect or open the MiniRunner app.");
        } else {
            let mode = if cfg.is_fixed() {
                fixed_label(cfg.runners.max_concurrent)
            } else if cfg.router.free_pool.is_some() {
                "Self-hosted pool".into()
            } else if cfg.router.github_auto {
                "GitHub Auto".into()
            } else if cfg.router.enabled {
                "Hybrid".into()
            } else {
                "This Mac only".into()
            };
            println!(
                "{mode} · {} · {}",
                cfg.runners.linux_runtime.as_str(),
                if cfg.router.free_pool.is_some() {
                    "self-hosted".into()
                } else {
                    cfg.local_label()
                }
            );
            if let Some(ids) = &cfg.github.fixed {
                if let Some(group) = ids.group() {
                    println!("Organization group · {} / {}", group.owner, group.name);
                } else if ids.per_repository() {
                    println!(
                        "{} registered · {} simultaneous on this Mac",
                        fixed::bindings(&cfg.github)
                            .iter()
                            .map(|b| b.slots.len())
                            .sum::<usize>(),
                        cfg.runners.max_concurrent
                    );
                }
                for (repo, _) in fixed::repositories(&cfg.github) {
                    println!("  {repo}");
                }
            }
            if let Some(slug) = &cfg.github.device_app {
                println!("GitHub App · {slug} · device sign-in");
            }
            if cfg.router.free_pool.is_some_and(|p| p.hosted()) {
                println!(
                    "Offline heartbeat · {}",
                    if cfg.router.pool_standby {
                        "on · check the Worker separately"
                    } else {
                        "off"
                    }
                );
            }
            if !host.supervisor_running() {
                println!("Supervisor stopped. Run minirunner start or open the MiniRunner app.");
            } else if snapshot.now_unix == 0 {
                println!("Supervisor started. Waiting for the first check.");
            } else {
                if snapshot.docker_unavailable {
                    println!("Retrying {} automatically. New Linux runners will wait until Docker responds.", cfg.runners.linux_runtime.display_name());
                }
                if snapshot.paused {
                    println!(
                        "Paused · {}",
                        snapshot.pause_reason.as_deref().unwrap_or("manual")
                    );
                }
                println!(
                    "{} running, {} idle, {} available · limit {} of {}",
                    snapshot.active_slots,
                    snapshot.idle_slots,
                    snapshot.free_slots,
                    snapshot.concurrency_cap,
                    snapshot.max_concurrent
                );
                if let Some(decision) = &snapshot.free_pool {
                    if cfg.router.free_pool.is_some_and(|pool| pool.hosted()) {
                        let now = minirunner_core::timeutil::now_unix();
                        let published = match snapshot.sync_history.last() {
                            Some(sync) if !sync.ok => "publication failed",
                            Some(sync)
                                if now.checked_sub(sync.at_unix).is_some_and(|age| {
                                    age <= minirunner_core::free_pool::MAX_AGE
                                }) =>
                            {
                                &sync.overflow_label
                            }
                            Some(_) => "stale, check GitHub",
                            None => "pending",
                        };
                        println!(
                            "MINIRUNNER · {published} · GitHub {} · Blacksmith {}",
                            decision.github.description(false),
                            decision.blacksmith.description(false)
                        );
                    }
                } else if cfg.router.github_auto {
                    match snapshot.sync_history.last() {
                        Some(record) if record.ok => {
                            let age = minirunner_core::timeutil::now_unix()
                                .saturating_sub(record.at_unix);
                            println!(
                                "MINIRUNNER_CAPACITY · {} free · updated {age}s ago",
                                record.free_slots
                            );
                            if age > 90 {
                                println!("Signal expired. Auto jobs use GitHub-hosted runners.");
                            }
                        }
                        Some(_) => {
                            println!("Could not post capacity. Check Variables write access.")
                        }
                        None => println!("Waiting to post MINIRUNNER_CAPACITY to GitHub."),
                    }
                }
            }
            for w in &snapshot.workers {
                println!(
                    "  {} · {} · {} ({}s)",
                    w.repository,
                    w.status,
                    w.job_name.as_deref().unwrap_or(&w.id),
                    w.elapsed_sec
                );
            }
        }
        if let Some(queued) = snapshot.local_queued {
            println!("This Mac · {queued} queued");
        }
        if let Some(jobs) = snapshot.hosted_jobs {
            for (name, totals) in [("GitHub", jobs.github), ("Blacksmith", jobs.blacksmith)] {
                println!(
                    "{name} · {} running, {} queued",
                    totals.running, totals.queued
                );
            }
        }
        if let Some(held) = snapshot.reservations {
            println!(
                "Reserved · {} local, {} GitHub, {} Blacksmith",
                held.local, held.github, held.external
            );
        }
        if let Some(err) = snapshot.last_error {
            eprintln!("{err}");
        }
    }
    let report = collect_environment(root);
    let memory = minirunner_core::monitor::memory_reading();
    println!(
        "{} {} · {:.1} GB RAM, {:.1} GB available · {:.1} GB disk free",
        report.os_name,
        report.os_version,
        memory.total_gb,
        memory.available_gb,
        report.disk_free_gb
    );
    for card in &report.cards {
        println!("{}: {} ({})", card.title, card.health, card.detail);
    }
    if report.runtimes.readiness(LinuxRuntime::Colima) == Readiness::Unreachable {
        println!("Colima reports running but Docker did not respond. Check docker context ls and wait for any other jobs to finish before restarting.\n  {}",minirunner_host::env::COLIMA_RECOVERY);
    }
    if report.runtimes.readiness(LinuxRuntime::OrbStack) == Readiness::Unreachable {
        println!("Check docker --context orbstack info. Restarting interrupts all OrbStack containers. Wait for other jobs to finish first.\n  {}", minirunner_host::env::ORBSTACK_RECOVERY);
    }
    for tip in &report.tips {
        println!("tip: {tip}");
    }
}

pub fn start() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async {
        let host = match Host::open() {
            Ok(host) => host,
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        };
        println!("MiniRunner supervisor running. Ctrl-C to stop.");
        let supervise = host.clone();
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM");
        let mut task = tokio::spawn(async move { supervise.supervise().await });
        tokio::select! {
            result=&mut task=>{if let Err(e)=result {eprintln!("{e}");}return;},
            _=tokio::signal::ctrl_c()=>{},
            _=term.recv()=>{},
        }
        host.request_quit();
        let _ = task.await;
    });
}

pub fn stop() {
    let root = minirunner_core::config::default_work_root();
    match std::fs::write(root.join("stop-request"), []) {
        Ok(()) => println!("Requested CLI supervisor shutdown after running jobs finish."),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
