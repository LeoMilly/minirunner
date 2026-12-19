use minirunner_core::config::default_config_path;
use minirunner_host::{collect_environment, install_colima, Host};

pub fn help() {
    println!(
        "MiniRunner\n\n  minirunner            open the menu bar UI\n  minirunner install    install and start Colima, no window\n  minirunner status     print environment and runner status\n  minirunner start      run the supervisor without a window\n"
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
    let report = collect_environment(root);
    let memory = minirunner_core::monitor::memory_reading();
    println!(
        "{} {} · {:.1} GB RAM, {:.1} GB available · {:.1} GB disk free",
        report.os_name, report.os_version, memory.total_gb, memory.available_gb, report.disk_free_gb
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
        let task = tokio::spawn(async move { supervise.supervise().await });
        let _ = tokio::signal::ctrl_c().await;
        host.request_quit();
        host.publish_offline().await;
        let _ = task.await;
    });
}
