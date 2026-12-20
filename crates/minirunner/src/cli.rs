use minirunner_core::config::default_config_path;
use minirunner_host::{collect_environment, install_colima, Host};

pub fn help() {
    println!(
        "MiniRunner\n\n  minirunner            open the menu bar UI\n  minirunner install    install and start Colima, no window\n  minirunner status     print environment and runner status\n  minirunner start      run the supervisor without a window\n  minirunner stop       drain and stop the CLI supervisor\n"
    );
}

pub fn install() {
    let root = default_config_path()
        .parent()
        .map(|dir| dir.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let cache = minirunner_core::config::Config::load_or_default(&default_config_path())
        .map(|config| config.cache_root())
        .unwrap_or(root);
    match install_colima(cache) {
        Ok(result) => {
            print!("{}", result.log);
            println!("{}", result.detail);
            if !result.ok {
                std::process::exit(1);
            }
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

pub fn status() {
    let config_path = default_config_path();
    let root = minirunner_core::config::Config::load_or_default(&config_path)
        .map(|config| config.cache_root())
        .unwrap_or_else(|_| config_path.clone());
    if let Ok(snapshot) = Host::open().and_then(|host| host.snapshot()) {
        println!(
            "{} busy, {} idle, {} available",
            snapshot.active_slots, snapshot.idle_slots, snapshot.free_slots
        );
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
