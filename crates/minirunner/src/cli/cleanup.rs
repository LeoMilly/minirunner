use minirunner_core::config::{default_config_path, expand_tilde, CacheConfig, Config};
use minirunner_core::monitor::disk_usage_gb;
use minirunner_host::cleanup;
use std::path::Path;

const HELP: &str = "\
minirunner cleanup                       Preview local disk-pressure cleanup
minirunner cleanup --apply               Apply the same age, space and activity checks
minirunner cleanup --enable | --disable  Control all automatic cache eviction
minirunner cleanup --threshold GIB       Set the free-space target above the hard floor
minirunner cleanup --add-project DIR     Enroll a Rust, Flutter or Next.js project
minirunner cleanup --remove-project DIR
minirunner cleanup --add-ci NAME         Enroll ~/Library/Caches/NAME (e.g. example-ci)
minirunner cleanup --remove-ci NAME
minirunner cleanup --add-runner DIR      Enroll a native GitHub runner under your home
minirunner cleanup --remove-runner DIR
minirunner cleanup --xcode on|off        Include Xcode indexes and intermediate files
minirunner cleanup --background on|off   Run local cleanup at login without starting runners

Below the target, local cleanup skips the last 24 hours, active builds and releases.
Enrolled runners only qualify for ignored .next and pnpm node_modules after 7 days.
The supervisor separately manages MiniRunner's own cache by age, size and disk space.";

fn edit(c: &mut CacheConfig, args: &[String]) -> Result<(), String> {
    match args {
        [action] if matches!(action.as_str(), "--enable" | "--disable") => {
            c.auto_cleanup = action == "--enable";
        }
        [action, amount] if action == "--threshold" => {
            c.disk_free_watermark_gb =
                amount.parse().map_err(|_| "Enter a whole number of GiB.")?;
        }
        [action, state] if action == "--xcode" && matches!(state.as_str(), "on" | "off") => {
            c.cleanup_xcode = state == "on";
        }
        [action, value]
            if matches!(
                action.as_str(),
                "--add-project"
                    | "--remove-project"
                    | "--add-ci"
                    | "--remove-ci"
                    | "--add-runner"
                    | "--remove-runner"
            ) =>
        {
            let (list, name) = if action.ends_with("-project") {
                let name = cleanup::project_name(value, action == "--add-project")?;
                (&mut c.cleanup_projects, name)
            } else if action.ends_with("-runner") {
                let name = cleanup::runner_name(value, action == "--add-runner")?;
                (&mut c.cleanup_runners, name)
            } else {
                (&mut c.cleanup_ci, value.clone())
            };
            if action.starts_with("--remove") {
                list.retain(|item| item != &name);
            } else if !list.contains(&name) {
                list.push(name);
            }
        }
        _ => return Err(HELP.into()),
    }
    minirunner_core::cache::pressure::validate_sources(c).map_err(String::from)
}

fn status(c: &CacheConfig, home: &Path) {
    let state = if c.auto_cleanup { "on" } else { "off" };
    let free = disk_usage_gb(home)
        .map(|(gb, _)| format!("{gb:.1} GiB"))
        .unwrap_or_else(|| "unknown".into());
    println!(
        "Automatic cleanup {state} · {free} free · target {} GiB · hard floor {} GiB",
        c.disk_free_watermark_gb, c.disk_hard_floor_gb
    );
    println!(
        "MiniRunner cache · {} GiB limit · {} days",
        c.max_total_gb, c.max_age_days
    );
    for name in &c.cleanup_projects {
        println!("  Project  {name}");
    }
    for name in &c.cleanup_ci {
        println!("  CI cache ~/Library/Caches/{name}");
    }
    for name in &c.cleanup_runners {
        println!("  Runner   {name} · .next and pnpm dependencies after 7 days");
    }
    if c.cleanup_xcode {
        println!("  Xcode    DerivedData indexes and intermediate files");
    }
    if let Some(last) = cleanup::last_cleanup() {
        let ago = minirunner_core::timeutil::now_unix().saturating_sub(last.at_unix) / 60;
        println!(
            "Last cleanup · {} entries · {:.2} GiB more free · {ago} minutes ago",
            last.count,
            last.recovered_bytes as f64 / 1073741824.
        );
    }
}

pub(crate) fn run(args: Vec<String>) -> Result<(), String> {
    let args = args.as_slice();
    if matches!(args, [s] if s == "--help" || s == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if matches!(args, [s] if s == "--watch") {
        cleanup::watch()
    }
    if let [action, state] = args {
        if action == "--background" && matches!(state.as_str(), "on" | "off") {
            minirunner_host::launch::set_cleanup_login(state == "on")?;
            println!("Local cleanup at login {state}.");
            return Ok(());
        }
    }
    let path = default_config_path();
    let mut cfg = if path.try_exists().map_err(|e| e.to_string())? {
        Config::load_path(&path).map_err(|e| e.to_string())?
    } else {
        Config::default()
    };
    let apply = matches!(args, [s] if s == "--apply");
    if !args.is_empty() && !apply && !matches!(args, [s] if s == "--dry-run") {
        edit(&mut cfg.cache, args)?;
        cfg.save_to_path(&path).map_err(|e| e.to_string())?;
        status(&cfg.cache, &expand_tilde("~"));
        return Ok(());
    }
    status(&cfg.cache, &expand_tilde("~"));
    let result = cleanup::local_pass(&cfg.cache, apply).map_err(|e| e.to_string())?;
    for path in &result.paths {
        println!("  {}", path.display());
    }
    if result.deferred {
        println!("Deferred while the supervisor, a worker or a build owns the cache.");
    }
    let action = if apply {
        "Removed"
    } else {
        "Preview · would remove"
    };
    println!(
        "{action} {} local entries · {:.2} GiB estimated",
        result.paths.len(),
        result.estimated_bytes as f64 / 1073741824.
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_is_opt_in_and_deduplicated() {
        let mut c = CacheConfig::default();
        assert!(c.cleanup_ci.is_empty() && c.cleanup_projects.is_empty());
        for _ in 0..2 {
            edit(&mut c, &["--add-ci".into(), "demo-ci".into()]).unwrap();
        }
        assert_eq!(c.cleanup_ci, ["demo-ci"]);
        edit(&mut c, &["--remove-ci".into(), "demo-ci".into()]).unwrap();
        assert!(c.cleanup_ci.is_empty());
        assert!(edit(&mut c, &["--add-ci".into(), "../home-ci".into()]).is_err());
        assert!(edit(&mut c, &["--apply".into(), "--force".into()]).is_err());
    }
}
