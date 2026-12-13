//! Port of `commands/uninstall.go`.

use super::show_failure;
use crate::cli::Cmd;
use crate::ui;
use crate::uninstall::{Options, Service};

pub fn new_uninstall_cmd() -> Cmd {
    Cmd::new("uninstall")
        .short("Uninstall GHOX from your system")
        .long("Remove GHOX binary and optionally configuration files from your system")
        .bool_flag("force", "f", "Skip confirmation prompts")
        .bool_flag("purge", "p", "Remove configuration files as well")
        .bool_flag(
            "keep-config",
            "",
            "Keep configuration files (default when not using --purge)",
        )
        .bool_flag(
            "dry-run",
            "",
            "Show what would be removed without actually removing",
        )
        .run(|inv| {
            run_uninstall(
                inv.get_bool("force"),
                inv.get_bool("purge"),
                inv.get_bool("keep-config"),
                inv.get_bool("dry-run"),
            )
        })
}

pub fn run_uninstall(force: bool, purge: bool, keep_config: bool, dry_run: bool) {
    let svc = Service::new();
    ui::show_section("GHOX Uninstaller");
    println!();
    let preview = svc.preview();
    println!("Uninstall plan:");
    println!();
    if svc.binary_exists() {
        println!("  Binary: {}", preview.binary_path);
    } else {
        println!("  Binary: (not found)");
    }
    let note = if purge {
        "(removed: --purge)"
    } else if keep_config || force {
        "(kept; use --purge to remove)"
    } else {
        "(asked before removing; --purge removes, --keep-config keeps)"
    };
    for p in &preview.files_to_remove {
        if *p == preview.binary_path {
            continue;
        }
        println!("  Config: {p} {}", ui::muted(note));
    }
    if !preview.path_entry.is_empty() {
        println!("  PATH entry: {}", preview.path_entry);
    }
    println!();
    if dry_run {
        ui::show_info("Dry run mode - no files will be removed");
        return;
    }
    if !force && !ui::confirm("Do you want to uninstall GHOX?") {
        ui::show_info("Uninstallation cancelled");
        return;
    }
    let mut remove_config = purge;
    if !purge && !keep_config && !force {
        println!();
        remove_config = ui::confirm("Do you want to remove configuration files as well?");
    }
    let opts = Options {
        force,
        purge: remove_config,
        keep_config: keep_config && !remove_config,
        dry_run: false,
    };
    let result = svc.execute(opts);
    println!();
    if result.binary_removed {
        ui::show_success("Binary removed");
    } else if !svc.binary_exists() {
        ui::show_info("Binary was not installed");
    } else {
        show_failure("Failed to remove binary");
        println!();
        println!("{}", svc.manual_removal_instructions());
    }
    if result.config_removed {
        ui::show_success("Configuration files removed");
    } else if opts.purge && svc.config_exists() {
        ui::show_warning("Some configuration files could not be removed");
    } else if !opts.purge {
        ui::show_info("Configuration files preserved");
    }
    if result.path_updated {
        ui::show_success("PATH updated");
    }
    if !result.errors.is_empty() {
        println!();
        ui::show_warning("Some operations failed:");
        for e in &result.errors {
            println!("  - {e}");
        }
    }
    println!();
    if result.success || result.binary_removed {
        ui::show_success("GHOX has been uninstalled!");
        println!();
        println!("Thank you for using GHOX! 👋");
    } else {
        show_failure("Uninstallation incomplete");
        println!();
        println!("{}", svc.manual_removal_instructions());
    }
}
