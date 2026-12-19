mod cli;
mod ui;

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None | Some("ui") => ui::run(),
        #[cfg(debug_assertions)]
        Some("--snap") => ui::preview::capture(),
        Some("install") => cli::install(),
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
