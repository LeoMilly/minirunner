//! Generate one reviewable workflow at a time. Never modify an existing workflow.
use minirunner_core::{
    config::default_config_path,
    workflow::{Template, AUTO_CALLER},
    Config,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str =
    "minirunner init [--local | --pool | --auto | --router] [--print] [directory]";

pub fn run(args: Vec<String>) -> Result<(), String> {
    let mut print = false;
    let mut selected = None;
    let mut pool = false;
    let mut dir = None;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}\nCreate .github/workflows/minirunner.yml without overwriting files.\n--local waits for this Mac. --pool reads MINIRUNNER in a single job.\n--auto uses GitHub Auto for the test. --router creates .github/workflows/choose-runner.yml for existing jobs.\n--print previews the selected file without writing.\nAuto and router checks require GitHub Auto on the Mac and can incur charges.");
                return Ok(());
            }
            "--print" => print = true,
            "--router" if selected.is_none() => selected = Some(Template::Router),
            "--auto" | "--local" | "--pool" if selected.is_none() => {
                pool = arg == "--pool";
                selected = Some(Template::Check {
                    automatic: arg == "--auto",
                })
            }
            path if !path.starts_with('-') && dir.is_none() => dir = Some(PathBuf::from(path)),
            _ => return Err(USAGE.into()),
        }
    }
    let path = default_config_path();
    let mut config = if path.try_exists().map_err(|e| e.to_string())? {
        Config::load_path(&path).map_err(|e| e.to_string())?
    } else {
        Config::default()
    };
    let saved_pool = config.router.free_pool;
    if selected.is_some() {
        config.router.free_pool = pool.then(|| {
            saved_pool.unwrap_or_else(|| minirunner_core::config::FreePool::for_owner(true))
        });
    }
    let template = selected.unwrap_or(Template::Check {
        automatic: config.router.github_auto,
    });
    let auto = template != Template::Check { automatic: false };
    let yaml = template.render(&config);
    if print {
        print!("{yaml}");
        return Ok(());
    }
    let dir = dir.unwrap_or_else(|| PathBuf::from("."));
    let root = repository_root(&dir)?;
    if auto {
        eprintln!("GitHub Auto requires MINIRUNNER_CAPACITY. The routing check and GitHub-hosted builds may be billed.");
    }
    let created = write_new(&root, template, &yaml)?;
    println!(
        "{} {}",
        if created {
            "Created"
        } else {
            "Already configured in"
        },
        root.join(template.path()).display()
    );
    if template == Template::Router {
        println!("Review and commit the router in a trusted private repository. Add the route job to your workflow and include route in your build's needs. Keep your build steps.\n\n{AUTO_CALLER}");
    } else {
        println!("Review and commit this file in a trusted private repository. It runs on changes to the file and from Actions → MiniRunner check → Run workflow.");
    }
    if config.router.free_pool.is_some() {
        println!(
            "Review the pool configuration and any existing self-hosted runners before pushing."
        );
        if saved_pool.is_none() {
            println!("Enable the pool on the Mac first. For a new organization connection, use minirunner connect --org LOGIN --pool.");
        }
    } else if !config.onboarding_completed {
        println!(
            "On the runner Mac, run minirunner connect{} to finish setup.",
            if auto { " --auto" } else { "" }
        );
    } else if auto && !config.router.github_auto {
        println!("Enable GitHub Auto in the app before pushing the workflow.");
    }
    Ok(())
}

fn repository_root(dir: &Path) -> Result<PathBuf, String> {
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    if !dir.is_dir() {
        return Err("Choose a repository directory.".into());
    }
    dir.ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            "Run inside a Git repository, pass a directory, or use --print to preview the workflow."
                .into()
        })
}

fn write_new(root: &Path, template: Template, contents: &str) -> Result<bool, String> {
    let file = root.join(template.path());
    for path in [root.join(".github"), root.join(".github/workflows")] {
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(&path).is_ok_and(|m|m.is_dir()) => {}
            Err(_) => return Err(format!("Cannot create {}. Check permissions and remove any symlink from the workflow path.",path.display())),
        }
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
    {
        Ok(mut dest) => {
            dest.write_all(contents.as_bytes())
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(&file)
                .is_ok_and(|m| m.is_file() && m.len() == contents.len() as u64)
                && fs::read(&file).is_ok_and(|v| v == contents.as_bytes())
            {
                Ok(false)
            } else {
                Err(format!("{} already exists. Kept it unchanged. Use --print to review the suggested YAML.",file.display()))
            }
        }
        Err(e) => Err(e.to_string()),
    }
}
