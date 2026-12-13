//! Port of `cmd/ghox/commands`: the command tree and every command's behaviour.

pub mod account;
pub mod account_helpers;
pub mod clone;
pub mod dlx;
pub mod git_shortcuts;
pub mod health;
pub mod helpers;
pub mod interactive;
pub mod ssh;
pub mod uninstall;
pub mod update;
pub mod version;

pub use helpers::*;

use crate::cli::{Cli, Cmd};
use crate::{config, ui};
use std::io::Write;
use std::sync::atomic::{AtomicI32, Ordering};

static EXIT_STATUS: AtomicI32 = AtomicI32::new(0);

pub fn set_exit_status(code: i32) {
    EXIT_STATUS.store(code, Ordering::SeqCst);
}

pub fn exit_status() -> i32 {
    EXIT_STATUS.load(Ordering::SeqCst)
}

/// Prints an error and makes the process exit with status 1.
pub fn show_failure(message: &str) {
    set_exit_status(1);
    ui::show_error(message);
}

/// Flushes stdout/stderr and exits.
pub fn exit(code: i32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(code)
}

pub fn load_config_or_exit() -> config::AppConfig {
    match config::load() {
        Ok(c) => c,
        Err(e) => {
            ui::show_error(&format!("Failed to load config: {e}"));
            exit(1)
        }
    }
}

pub fn new_root_cmd() -> Cmd {
    let mut root = Cmd::new("ghox")
        .short("Beautiful GitHub Account Switcher & Universal Downloader")
        .long("GHOX - Interactive CLI tool for managing multiple GitHub accounts per repository with universal download capabilities")
        .version(crate::VERSION)
        .run(|_| interactive::run_interactive())
        .sub(version::new_version_cmd())
        .sub(account::new_status_cmd())
        .sub(account::new_list_cmd())
        .sub(account::new_switch_cmd())
        .sub(health::new_health_cmd())
        .sub(health::new_log_cmd())
        .sub(account::new_add_cmd())
        .sub(account::new_remove_cmd())
        .sub(account::new_edit_cmd())
        .sub(ssh::new_ssh_cmd())
        .sub(ssh::new_global_ssh_cmd())
        .sub(ssh::new_test_cmd())
        .sub(dlx::new_dlx_cmd())
        .sub(update::new_update_cmd())
        .sub(uninstall::new_uninstall_cmd());
    for c in git_shortcuts::git_shortcuts() {
        root = root.sub(c);
    }
    root
}

/// Clone URLs given as the first argument (`ghox <url> [dir]`).
pub fn is_git_url(s: &str) -> bool {
    s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("git@")
        || s.starts_with("ssh://")
}

fn install_signal_handler() {
    let _ = ctrlc::set_handler(|| {
        println!();
        ui::show_success("Thank you for using GHOX! 👋");
        exit(130);
    });
}

/// The program: returns the exit status.
pub fn execute(args: Vec<String>) -> i32 {
    install_signal_handler();
    crate::update::cleanup_old_binary();
    if let Some(first) = args.first() {
        if is_git_url(first) {
            let target = args.get(1).cloned().unwrap_or_default();
            clone::run_clone(first, &target);
            return exit_status();
        }
    }
    let mut cli = Cli::new(new_root_cmd());
    if let Err(e) = cli.execute_c(&args) {
        show_failure(&e);
        return 1;
    }
    exit_status()
}
