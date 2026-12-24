//! Interactive sign-in for a distributor-owned public GitHub App.
use super::*;
use std::process::Command;

fn read(prompt: &str) -> Result<String, String> {
    print!("{prompt} ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut answer = String::new();
    if io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?
        == 0
    {
        return Err("Canceled.".into());
    }
    Ok(answer.trim().to_owned())
}

pub(super) fn prompt() -> Result<device::App, String> {
    let link = read("Paste the trusted publisher’s GitHub App link, or press Return to cancel.")?;
    if link.is_empty() {
        return Err("Canceled.".into());
    }
    device::App::parse(&link)
}

fn indices(raw: &str, size: usize) -> Option<Vec<usize>> {
    let mut selected = Vec::new();
    for item in raw.split(',') {
        let index = item.trim().parse::<usize>().ok()?.checked_sub(1)?;
        if index >= size || selected.contains(&index) {
            return None;
        }
        selected.push(index);
    }
    Some(selected)
}

fn open(url: &str) {
    let _ = Command::new("/usr/bin/open").arg(url).status();
}

pub(super) fn connect(app: &device::App) -> Result<Verified, String> {
    println!("Sign in to https://github.com/apps/{} and check the publisher before approving.\nThe publisher can administer all repositories granted on GitHub and write Actions variables, even in repositories you skip on this Mac. It reads Actions, metadata and organization administration.",app.slug);
    confirm("Sign in with GitHub?")?;
    let mut conn = device::public::login(app, &Default::default(), |code| {
        println!(
            "Enter {code} at {}. Keep this code private.",
            device::VERIFY_URL
        );
        open(device::VERIFY_URL);
    })?;
    loop {
        let choices = conn.choices();
        println!("Signed in as @{}", choices.login);
        if choices.accounts.is_empty() {
            println!("Choose Only select repositories and select trusted private repositories. An organization owner may need to approve the installation.\n{}",app.install_url());
            confirm("Open GitHub to install the App?")?;
            open(&app.install_url());
            confirm("After approval, check access again?")?;
            conn.refresh()?;
            continue;
        }
        if choices.accounts.len() > 1 {
            for (index, (name, org)) in choices.accounts.iter().enumerate() {
                println!(
                    "  {}. {} ({})",
                    index + 1,
                    name,
                    if *org { "organization" } else { "personal" }
                );
            }
            let answer = read("Enter an account number or r to refresh.")?;
            if answer == "r" {
                conn.refresh()?;
                continue;
            }
            match indices(&answer, choices.accounts.len()).as_deref() {
                Some([index]) => conn.select(*index)?,
                _ => {
                    eprintln!("Choose one listed account.");
                    continue;
                }
            }
        }
        let choices = conn.choices();
        let (owner, organization) = choices
            .accounts
            .get(choices.selected.ok_or("Choose an account.")?)
            .ok_or("Unknown account.")?;
        println!("Private repositories you administer in {owner}");
        if choices.repositories.is_empty() {
            println!("No eligible repositories. Check your administrator role and repository access at {}.",app.install_url());
            confirm("After updating access, check again?")?;
            conn.refresh()?;
            continue;
        }
        for (index, name) in choices.repositories.iter().enumerate() {
            println!("  {}. {name}", index + 1);
        }
        let answer = read("Enter repository numbers separated by commas, or r to refresh.")?;
        if answer == "r" {
            conn.refresh()?;
            continue;
        }
        let Some(selection) = indices(&answer, choices.repositories.len()) else {
            eprintln!("Select at least one distinct repository by number.");
            continue;
        };
        if *organization {
            println!("This Mac will publish MINIRUNNER for the free pool. Keep one publisher per repository. Check blocking $0 limits on GitHub and Blacksmith.");
        } else {
            println!("Personal repositories accept self-hosted jobs on this Mac only.");
        }
        return conn.confirm(&selection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_selection_is_one_based_unique_and_bounded() {
        assert_eq!(indices("3, 1", 3), Some(vec![2, 0]));
        for raw in ["", "0", "-1", "*", "1,", "2,2", "4", "1,4", "1,a"] {
            assert!(indices(raw, 3).is_none());
        }
    }
}
