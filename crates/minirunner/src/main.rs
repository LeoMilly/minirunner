mod cli;
mod init;
mod ui;

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let args: Vec<_> = args.collect();
    match command.as_deref() {
        None | Some("ui") => ui::run(),
        #[cfg(debug_assertions)]
        Some("--snap") => ui::preview::capture(),
        Some(
            cmd @ ("connect" | "install" | "init" | "standby" | "team" | "public-app" | "cleanup"),
        ) => {
            let result = match cmd {
                "connect" => cli::connect(args),
                "cleanup" => cli::cleanup(args),
                "install" => cli::install(args),
                "team" => cli::team(args),
                "public-app" => cli::public_app(args),
                "standby" => cli::standby(args),
                _ => init::run(args),
            };
            if let Err(message) = result {
                eprintln!("{message}");
                std::process::exit(1);
            }
        }
        Some("status") => cli::status(),
        Some("stop") => cli::stop(),
        Some("start") => cli::start(),
        Some("help") | Some("--help") | Some("-h") => cli::help(),
        Some(other) => {
            eprintln!("unknown command: {other}");
            cli::help();
            std::process::exit(2);
        }
    }
}
