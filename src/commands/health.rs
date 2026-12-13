//! Port of `commands/health.go`: `health` and `log`.

use super::{expand_key_path, get_platform_info, set_exit_status, show_failure};
use crate::account::Manager;
use crate::cli::Cmd;
use crate::config::{self, HealthStatus};
use crate::{git, ssh, ui};

pub fn new_health_cmd() -> Cmd {
    Cmd::new("health")
        .short("Check health of all accounts")
        .run(|_| run_health_check())
}

pub fn new_log_cmd() -> Cmd {
    Cmd::new("log")
        .short("Show activity log")
        .run(|_| run_activity_log())
}

pub fn run_health_check() {
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    if cfg.accounts.is_empty() {
        ui::show_warning("No accounts configured");
        return;
    }
    ui::show_section("Health Check");
    let fixed = ssh::fix_all_key_permissions();
    if fixed > 0 {
        ui::show_success(&format!("✓ Fixed permissions for {fixed} SSH key(s)"));
    }
    let checked_at = crate::account::now_rfc3339();
    let mut statuses = Vec::new();
    let total = cfg.accounts.len();
    let (mut healthy, mut warnings, mut errors) = (0, 0, 0);
    for acc in &cfg.accounts {
        let p = get_platform_info(acc);
        println!(
            "\n{} {} {} ({})",
            ui::primary("Checking:"),
            acc.name,
            p.icon,
            p.name
        );
        let (mut passed, mut failed) = (0, 0);
        let mut status = HealthStatus {
            account_name: acc.name.clone(),
            last_checked: checked_at.clone(),
            ..Default::default()
        };
        if let Some(s) = &acc.ssh {
            let expanded = expand_key_path(&s.key_path);
            let mut spinner = ui::Spinner::new(&format!("  Testing SSH with {}...", s.key_path));
            spinner.start();
            let (ok, msg) = ssh::test_connection_with_key(&p.host, &expanded);
            status.ssh_valid = Some(ok);
            if ok {
                passed += 1;
                spinner.stop_with_success(&format!("  SSH: {msg}"));
            } else {
                status.ssh_error = msg.clone();
                spinner.stop_with_error(&format!("  SSH: {msg}"));
                set_exit_status(1);
                failed += 1;
            }
        }
        if let Some(t) = &acc.token {
            let mut spinner = ui::Spinner::new("  Testing Token...");
            spinner.start();
            let (domain, api_url) = match &acc.platform {
                Some(pc) => (pc.domain.clone(), pc.api_url.clone()),
                None => (String::new(), String::new()),
            };
            let (ok, msg) = git::test_token_auth_for_platform(
                &p.kind,
                &domain,
                &api_url,
                &t.username,
                &t.token,
            );
            status.token_valid = Some(ok);
            if ok {
                passed += 1;
                spinner.stop_with_success(&format!("  Token: {msg}"));
            } else {
                status.token_error = msg.clone();
                spinner.stop_with_error(&format!("  Token: {msg}"));
                set_exit_status(1);
                failed += 1;
            }
        }
        statuses.push(status);
        if failed == 0 && passed > 0 {
            healthy += 1;
        } else if failed > 0 && passed > 0 {
            warnings += 1;
        } else {
            if passed == 0 && failed == 0 {
                println!("{}", ui::muted("  No SSH key or token configured"));
            }
            errors += 1;
        }
    }
    cfg.health_checks = statuses;
    cfg.last_health_check = checked_at;
    if let Err(e) = config::save(&cfg) {
        ui::show_warning(&format!("Could not save health results: {e}"));
    }
    if errors > 0 {
        set_exit_status(1);
    }
    println!();
    ui::show_separator();
    println!();
    println!(
        "{} Total: {total} | {} Healthy: {healthy} | {} Warnings: {warnings} | {} Errors: {errors}",
        ui::primary("📊"),
        ui::success("✓"),
        ui::warning("⚠"),
        ui::error("✗"),
    );
}

pub fn run_activity_log() {
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    if cfg.activity_log.is_empty() {
        ui::show_info("No activity logged yet");
        return;
    }
    ui::show_section("Activity Log");
    let entries = Manager::new(&mut cfg).recent_activity(20);
    for e in entries {
        let status = if e.success {
            ui::success("✓")
        } else {
            ui::error("✗")
        };
        print!(
            "{} {} {} {}",
            status,
            ui::dim(&short_timestamp(&e.timestamp)),
            ui::primary(&e.action),
            e.account_name
        );
        if !e.repo_path.is_empty() {
            print!(" → {}", ui::accent(&e.repo_path));
        }
        if !e.method.is_empty() {
            print!(" ({})", e.method);
        }
        println!();
    }
}

/// RFC3339 → local "2006-01-02 15:04:05"; other values are returned unchanged.
pub fn short_timestamp(ts: &str) -> String {
    match crate::account::parse_rfc3339(ts) {
        Some(t) => t
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string(),
        None => ts.to_string(),
    }
}
