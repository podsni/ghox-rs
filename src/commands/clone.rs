//! Port of `commands/clone.go`: `ghox <url> [dir]`.

use super::{load_config_or_exit, set_exit_status, show_failure};
use crate::account::{Manager, Method};
use crate::{config, git, ui};

/// Go's `fmt.Sscanf(s, "%d", &n)`: optional sign and leading decimal digits.
pub fn scan_int(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '_')
        .filter(|c| *c != '_')
        .collect();
    match digits.parse::<i64>() {
        Ok(n) if neg => -n,
        Ok(n) => n,
        Err(_) => 0,
    }
}

pub fn run_clone(repo_url: &str, target_dir: &str) {
    let mut cfg = load_config_or_exit();
    ui::show_title();
    ui::show_info(&format!("Cloning: {repo_url}"));
    let info = match git::parse_url(repo_url) {
        Ok(i) => i,
        Err(e) => {
            show_failure(&format!("Invalid URL: {e}"));
            return;
        }
    };
    if !cfg.accounts.is_empty() {
        println!(
            "{}",
            ui::primary("Select account (or press Enter to skip):")
        );
        for (i, acc) in cfg.accounts.iter().enumerate() {
            println!("  {} {}", ui::dim(&format!("[{}]", i + 1)), acc.name);
        }
        println!("  {} Skip account setup", ui::dim("[0]"));
        let idx = scan_int(&ui::prompt("Enter choice"));
        if idx > 0 && (idx as usize) <= cfg.accounts.len() {
            let acc = cfg.accounts[idx as usize - 1].clone();
            let mut spinner = ui::Spinner::new("Cloning repository...");
            spinner.start();
            let dir = match git::clone::clone_with_identity(
                repo_url,
                target_dir,
                &acc.git_user_name,
                &acc.git_email,
            ) {
                Ok(d) => d,
                Err(e) => {
                    spinner.stop_with_error(&format!("Clone failed: {e}"));
                    set_exit_status(1);
                    return;
                }
            };
            spinner.stop_with_success(&format!("Cloned to: {dir}"));
            let method = if acc.ssh.is_none() && acc.token.is_some() {
                Method::Token
            } else {
                Method::Ssh
            };
            match Manager::new(&mut cfg).switch(&acc.name, method, &dir) {
                Err(e) => ui::show_warning(&format!("Failed to set up account: {e}")),
                Ok(()) => ui::show_success(&format!("Account '{}' configured", acc.name)),
            }
            let _ = config::save(&cfg);
            return;
        }
    }
    let mut spinner = ui::Spinner::new("Cloning repository...");
    spinner.start();
    let dir = match git::clone::clone(repo_url, target_dir) {
        Ok(d) => d,
        Err(e) => {
            spinner.stop_with_error(&format!("Clone failed: {e}"));
            set_exit_status(1);
            return;
        }
    };
    spinner.stop_with_success(&format!("Cloned to: {dir}"));
    ui::show_info(&format!("Repository: {}/{}", info.owner, info.repo));
}

#[cfg(test)]
mod tests {
    #[test]
    fn scan() {
        assert_eq!(super::scan_int("2"), 2);
        assert_eq!(super::scan_int("2abc"), 2);
        assert_eq!(super::scan_int(""), 0);
        assert_eq!(super::scan_int("x"), 0);
        assert_eq!(super::scan_int("-1"), -1);
    }
}
