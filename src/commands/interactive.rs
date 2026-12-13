//! Port of `commands/interactive.go`: the main menu.

use super::{account, dlx, health, set_exit_status, show_failure, ssh};
use crate::account::{self as acct, Manager};
use crate::config::{self, AppConfig};
use crate::git;
use crate::ui::{self, BoxKind, SelectorItem};

pub fn run_interactive() {
    ui::show_title();
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    let items = [
        SelectorItem::new(
            "🔄 Switch account",
            "Switch account for current repository",
            "switch",
        ),
        SelectorItem::new("📋 List accounts", "Show all configured accounts", "list"),
        SelectorItem::new("➕ Add account", "Add a new GitHub account", "add"),
        SelectorItem::new("✏️  Edit account", "Modify an existing account", "edit"),
        SelectorItem::new("🗑️  Remove account", "Delete an account", "remove"),
        SelectorItem::new(
            "🔑 SSH Management",
            "Generate, import, or manage SSH keys",
            "ssh",
        ),
        SelectorItem::new(
            "🌐 Switch SSH globally",
            "Change global SSH configuration",
            "globalssh",
        ),
        SelectorItem::new(
            "📥 Download (dlx)",
            "Download files from URLs or Git repos",
            "dlx",
        ),
        SelectorItem::new(
            "🧪 Test connection",
            "Test SSH/Token authentication",
            "test",
        ),
        SelectorItem::new("🏥 Health check", "Check all account connections", "health"),
        SelectorItem::new("📜 Activity log", "View recent activity", "log"),
        SelectorItem::new("🚪 Exit", "Quit GHOX", "exit"),
    ];
    loop {
        show_repository_context(&mut cfg);
        let idx = match ui::run_selector(
            "Main Menu (↑/k ↓/j navigate, enter/l select, q quit)",
            &items,
        ) {
            Ok(Some(i)) => i,
            _ => {
                ui::show_separator();
                ui::show_success("Thank you for using GHOX! 👋");
                return;
            }
        };
        println!();
        match items[idx].value.as_str() {
            "switch" => account::run_switch(),
            "list" => account::run_list(),
            "add" => account::run_add_account(&mut cfg),
            "edit" => account::run_edit_account(&mut cfg, None),
            "remove" => account::run_remove_account(&mut cfg, None),
            "ssh" => ssh::run_ssh_menu(&mut cfg),
            "globalssh" => ssh::run_switch_global_ssh(&mut cfg),
            "dlx" => dlx::run_dlx_menu(),
            "test" => ssh::run_test_connection(&mut cfg),
            "health" => health::run_health_check(),
            "log" => health::run_activity_log(),
            _ => {
                ui::show_separator();
                ui::show_success("Thank you for using GHOX! 👋");
                return;
            }
        }
        println!();
        ui::prompt("Press Enter to continue...");
        set_exit_status(0);
        if let Ok(c) = config::load() {
            cfg = c;
        }
    }
}

pub fn show_repository_context(cfg: &mut AppConfig) {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !git::is_git_repo(&cwd) {
        ui::show_box(
            &ui::muted("Run ghox inside a Git repository to see active account details."),
            "Repository Context",
            BoxKind::Info,
        );
        return;
    }
    let active = Manager::new(cfg).detect_active(&cwd);
    let remote = acct::get_remote_info(&cwd);
    let (user_name, user_email) = git::get_current_user(&cwd);
    let mut lines = Vec::new();
    if let Some(r) = &remote {
        lines.push(format!("Repository: {}", ui::accent(&r.repo_path)));
        lines.push(format!(
            "Auth Type: {}",
            ui::secondary(&r.auth_type.to_uppercase())
        ));
    }
    if !user_name.is_empty() {
        lines.push(format!("Git User: {user_name}"));
    }
    if !user_email.is_empty() {
        lines.push(format!("Git Email: {user_email}"));
    }
    if !active.is_empty() {
        lines.push(format!("Active Account: {}", ui::success(&active)));
    } else {
        lines.push(ui::warning("Active account could not be detected"));
    }
    let kind = if active.is_empty() {
        BoxKind::Warning
    } else {
        BoxKind::Success
    };
    ui::show_box(&lines.join("\n"), "Repository Context", kind);
}
