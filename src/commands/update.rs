//! Port of `commands/update.go`: self-update and rollback.

use super::show_failure;
use crate::cli::{Cmd, Invocation};
use crate::update::{self, Updater};
use crate::{ui, VERSION};
use std::time::{Duration, Instant};

pub fn new_update_cmd() -> Cmd {
    Cmd::new("update")
        .short("Update ghox to the latest version")
        .long("Check for updates, download and install the latest version of ghox")
        .bool_flag("check", "c", "Check for updates without installing")
        .bool_flag("changelog", "", "Show changelog before updating")
        .bool_flag("rollback", "", "Rollback to previous version")
        .bool_flag("force", "f", "Force update without confirmation")
        .bool_flag("yes", "y", "Auto-confirm prompts")
        .run(run_update)
}

fn check_permissions() -> bool {
    match update::permissions::check_update_permissions() {
        Err(e) => {
            show_failure(&format!("Failed to check permissions: {e}"));
            false
        }
        Ok(Some(p)) => {
            show_failure(&p.instruction);
            false
        }
        Ok(None) => true,
    }
}

fn run_update(inv: &Invocation) {
    let auto_yes = inv.get_bool("force") || inv.get_bool("yes");
    if inv.get_bool("rollback") {
        run_rollback(auto_yes);
        return;
    }
    let updater = match Updater::new(VERSION) {
        Ok(u) => u,
        Err(e) => {
            show_failure(&format!("Failed to initialize updater: {e}"));
            return;
        }
    };
    ui::show_info("Checking for updates...");
    let (release, has_update) = match updater.check_for_update() {
        Ok(r) => r,
        Err(e) => {
            show_failure(&format!("Failed to check for updates: {e}"));
            return;
        }
    };
    if !has_update {
        ui::show_success(&format!(
            "You're already running the latest version (v{VERSION})"
        ));
        return;
    }
    println!();
    ui::show_info(&format!("Current version: v{VERSION}"));
    ui::show_success(&format!("Latest version:  {}", release.tag_name));
    println!();
    if inv.get_bool("changelog") {
        show_changelog(&updater);
    }
    if inv.get_bool("check") {
        ui::show_info("Run 'ghox update' to install the latest version");
        return;
    }
    if !check_permissions() {
        return;
    }
    if !auto_yes && !ui::confirm("Do you want to update?") {
        ui::show_info("Update cancelled");
        return;
    }
    ui::show_info("Downloading update...");
    let show_progress = ui::is_terminal();
    let mut last_draw: Option<Instant> = None;
    let result = updater.update(&release, &mut |current, total| {
        if !show_progress || total == 0 {
            return;
        }
        let now = Instant::now();
        if last_draw.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(100))
            || current >= total
        {
            last_draw = Some(now);
            let percent = current as f64 / total as f64 * 100.0;
            ui::print_prompt(format!(
                "\r\x1b[KDownloading: {percent:.1}% ({:.1} / {:.1} MB)",
                current as f64 / 1048576.0,
                total as f64 / 1048576.0
            ));
        }
    });
    if show_progress {
        println!();
    }
    if let Err(e) = result {
        show_failure(&format!("Update failed: {e}"));
        if updater.has_backup() {
            ui::show_info("You can rollback to the previous version with: ghox update --rollback");
        }
        return;
    }
    ui::show_success(&format!("Successfully updated to {}!", release.tag_name));
    ui::show_info("Please restart ghox to use the new version");
}

fn run_rollback(auto_yes: bool) {
    let updater = match Updater::new(VERSION) {
        Ok(u) => u,
        Err(e) => {
            show_failure(&format!("Failed to initialize updater: {e}"));
            return;
        }
    };
    if !updater.has_backup() {
        show_failure("No backup available for rollback");
        return;
    }
    if !check_permissions() {
        return;
    }
    if !auto_yes && !ui::confirm("Do you want to rollback to the previous version?") {
        ui::show_info("Rollback cancelled");
        return;
    }
    ui::show_info("Rolling back to previous version...");
    if let Err(e) = updater.rollback() {
        show_failure(&format!("Rollback failed: {e}"));
        return;
    }
    ui::show_success("Successfully rolled back to previous version!");
    ui::show_info("Please restart ghox to use the restored version");
}

fn show_changelog(updater: &Updater) {
    let releases = match updater.get_changelog(VERSION) {
        Ok(r) => r,
        Err(e) => {
            show_failure(&format!("Failed to fetch changelog: {e}"));
            return;
        }
    };
    if releases.is_empty() {
        ui::show_info("No changelog available");
        return;
    }
    println!("\n📋 Changelog:");
    println!("{}", "-".repeat(50));
    println!("{}", update::format_changelog(&releases));
    println!("{}", "-".repeat(50));
}
