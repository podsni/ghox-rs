//! Port of `commands/account.go`: status, list, switch, add, edit, remove.

use super::account_helpers::{ensure_key_exists, platform_allows_domain, prompt_domain};
use super::{get_platform_info, load_config_or_exit, show_failure};
use crate::account::{self as acct, eq_fold, Manager, Method};
use crate::cli::{Args, Cmd};
use crate::config::{self, Account, AppConfig, PlatformConfig, SshConfig, TokenConfig};
use crate::ui::{self, SelectorItem};
use crate::{git, ssh};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

static SWITCH_FORCE: AtomicBool = AtomicBool::new(false);
static REMOVE_SKIP_CONFIRM: AtomicBool = AtomicBool::new(false);

fn cwd() -> String {
    std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn new_list_cmd() -> Cmd {
    Cmd::new("list")
        .short("List all configured accounts")
        .run(|_| run_list())
}

pub fn new_status_cmd() -> Cmd {
    Cmd::new("status")
        .short("Show current repository status")
        .run(|_| run_status())
}

pub fn new_switch_cmd() -> Cmd {
    Cmd::new("switch [account]")
        .short("Switch this repository to an account")
        .long("Switch the current repository to an account: sets the local git\nuser.name/user.email, rewrites the origin URL (SSH or HTTPS) and configures\nthe SSH key (core.sshCommand) or token (credential store) for this repository\nonly. Without an account name an interactive selector is shown.")
        .example("  ghox switch work\n  ghox switch work --method token")
        .args(Args::Max(1))
        .string_flag("method", "m", "", "authentication method: ssh or token (default: ssh when configured)")
        .bool_flag("force", "f", "switch even if origin is on a different host than the account")
        .run(|inv| {
            let method = inv.get_string("method");
            if !method.is_empty() && method != "ssh" && method != "token" {
                show_failure(&format!("Invalid --method {} (use ssh or token)", crate::gojson::go_quote(&method)));
                return;
            }
            if let Some(name) = inv.args.first() {
                SWITCH_FORCE.store(inv.get_bool("force"), Ordering::SeqCst);
                run_switch_to(name, &method);
            } else {
                run_switch();
            }
        })
}

/// Warns when origin is on another host; asks (interactive) or requires --force.
fn confirm_host_change(m: &Manager, name: &str, repo: &str, interactive: bool) -> bool {
    let Some((remote_host, acct_host)) = m.host_mismatch(name, repo) else {
        return true;
    };
    ui::show_warning(&format!(
        "origin is on {remote_host} but account '{name}' uses {acct_host}; switching would point origin at {acct_host}"
    ));
    if interactive {
        return ui::confirm("Switch anyway?");
    }
    if SWITCH_FORCE.load(Ordering::SeqCst) {
        return true;
    }
    show_failure("Not switched (use --force to switch anyway)");
    false
}

pub fn new_add_cmd() -> Cmd {
    Cmd::new("add").short("Add a new account").run(|_| {
        let mut cfg = load_config_or_exit();
        run_add_account(&mut cfg);
    })
}

pub fn new_remove_cmd() -> Cmd {
    Cmd::new("remove [account]")
        .short("Remove an account")
        .args(Args::Max(1))
        .bool_flag("yes", "y", "do not ask for confirmation")
        .run(|inv| {
            let mut cfg = load_config_or_exit();
            REMOVE_SKIP_CONFIRM.store(inv.get_bool("yes"), Ordering::SeqCst);
            run_remove_account(&mut cfg, inv.args.first().map(String::as_str));
        })
}

pub fn new_edit_cmd() -> Cmd {
    Cmd::new("edit [account]")
        .short("Edit an account")
        .args(Args::Max(1))
        .run(|inv| {
            let mut cfg = load_config_or_exit();
            run_edit_account(&mut cfg, inv.args.first().map(String::as_str));
        })
}

pub fn run_status() {
    let mut cfg = load_config_or_exit();
    let cwd = cwd();
    if !git::is_git_repo(&cwd) {
        show_failure("Not in a git repository");
        return;
    }
    println!();
    println!("{}", ui::primary("📊 Repository Status"));
    ui::show_separator();
    let manager = Manager::new(&mut cfg);
    let score = manager.detect_active_with_score(&cwd);
    let remote = acct::get_remote_info(&cwd);
    let (user_name, user_email) = git::get_current_user(&cwd);
    let branch = git::get_current_branch(&cwd);
    if let Some(r) = &remote {
        ui::show_key_value("Repository", &r.repo_path);
        ui::show_key_value("Remote URL", &r.remote_url);
        ui::show_key_value("Auth Type", &r.auth_type.to_uppercase());
        ui::show_key_value("Platform", &acct::get_platform_display(&r.platform, ""));
    }
    println!();
    println!("{}", ui::primary("👤 Git Identity"));
    ui::show_separator();
    ui::show_key_value("Name", &user_name);
    ui::show_key_value("Email", &user_email);
    println!();
    println!("{}", ui::primary("🔐 Active Account"));
    ui::show_separator();
    match &score {
        Some(s) if s.is_active && s.ambiguous => ui::show_warning(
            "Several accounts match this repository equally; run 'ghox switch <account>' to pick one",
        ),
        Some(s) if s.is_active => {
            ui::show_key_value("Account", &ui::success(&s.account_name));
            ui::show_key_value("Confidence", &format!("{}% ({})", s.score, s.matched_fields.join(", ")));
        }
        _ => {
            ui::show_warning("No matching account detected");
            if !user_name.is_empty() || !user_email.is_empty() {
                ui::show_info(&format!("Current identity: {user_name} <{user_email}>"));
            }
        }
    }
    if !branch.is_empty() {
        println!();
        println!("{}", ui::primary("🌿 Current Branch"));
        ui::show_separator();
        ui::show_key_value("Branch", &branch);
    }
}

pub fn run_list() {
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    if cfg.accounts.is_empty() {
        println!();
        println!("{}", ui::table::render_empty_account_list());
        return;
    }
    println!();
    println!("{}", ui::primary("📋 Configured Accounts"));
    ui::show_separator();
    let active = Manager::new(&mut cfg).detect_active(&cwd());
    let health: HashMap<String, config::HealthStatus> = cfg
        .health_checks
        .iter()
        .map(|h| (h.account_name.clone(), h.clone()))
        .collect();
    println!();
    print!(
        "{}",
        ui::table::render_account_table(&cfg.accounts, &active, &health)
    );
    println!();
    println!(
        "{}",
        ui::table::render_account_summary(cfg.accounts.len(), &active)
    );
}

pub fn run_switch() {
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    let cwd = cwd();
    if !git::is_git_repo(&cwd) {
        show_failure("Not in a git repository");
        return;
    }
    if cfg.accounts.is_empty() {
        ui::show_warning("No accounts configured");
        return;
    }
    let active = Manager::new(&mut cfg).detect_active(&cwd);
    let items: Vec<SelectorItem> = cfg
        .accounts
        .iter()
        .map(|a| {
            let mut methods = Vec::new();
            if a.ssh.is_some() {
                methods.push("🔑SSH");
            }
            if a.token.is_some() {
                methods.push("🔐Token");
            }
            let mut desc = format!(
                "{} {}",
                acct::get_platform_icon(&a.platform_type()),
                methods.join(" ")
            );
            if a.name == active {
                desc = format!("✓ ACTIVE • {desc}");
            }
            SelectorItem::new(a.name.clone(), desc, a.name.clone())
        })
        .collect();
    let idx = match ui::run_selector(
        "Select Account (↑/k ↓/j to navigate, enter/l to select)",
        &items,
    ) {
        Err(e) => {
            show_failure(&format!("Selection error: {e}"));
            return;
        }
        Ok(None) => {
            ui::show_info("Cancelled");
            return;
        }
        Ok(Some(i)) => i,
    };
    let acc = cfg.accounts[idx].clone();
    if !confirm_host_change(&Manager::new(&mut cfg), &acc.name, &cwd, true) {
        ui::show_info("Cancelled");
        return;
    }
    let mut method = Method::Ssh;
    if acc.ssh.is_some() && acc.token.is_some() {
        match ui::selector::select_method_interactive(true, true) {
            Err(e) => {
                show_failure(&format!("Selection error: {e}"));
                return;
            }
            Ok(m) if m.is_empty() => {
                ui::show_info("Cancelled");
                return;
            }
            Ok(m) => {
                if m == "token" {
                    method = Method::Token;
                }
            }
        }
    } else if acc.token.is_some() {
        method = Method::Token;
    }
    if let Err(e) = Manager::new(&mut cfg).switch(&acc.name, method, &cwd) {
        show_failure(&format!("Failed to switch account: {e}"));
        return;
    }
    if let Err(e) = config::save(&cfg) {
        ui::show_warning(&format!("Failed to save config: {e}"));
    }
    ui::show_success(&format!("Switched to account: {} ({method})", acc.name));
}

pub fn run_switch_to(account_name: &str, requested: &str) {
    let mut cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            show_failure(&format!("Failed to load config: {e}"));
            return;
        }
    };
    let cwd = cwd();
    if !git::is_git_repo(&cwd) {
        show_failure("Not in a git repository");
        return;
    }
    let Some(acc) = Manager::new(&mut cfg).find(account_name).cloned() else {
        show_failure(&format!("Account '{account_name}' not found"));
        return;
    };
    let method = match requested {
        "token" => Method::Token,
        "ssh" => Method::Ssh,
        _ if acc.ssh.is_none() && acc.token.is_some() => Method::Token,
        _ => Method::Ssh,
    };
    if method == Method::Ssh && acc.ssh.is_none() {
        show_failure(&format!("Account '{}' has no SSH key configured", acc.name));
        return;
    }
    if method == Method::Token && acc.token.is_none() {
        show_failure(&format!("Account '{}' has no token configured", acc.name));
        return;
    }
    if !confirm_host_change(&Manager::new(&mut cfg), &acc.name, &cwd, false) {
        return;
    }
    if let Err(e) = Manager::new(&mut cfg).switch(&acc.name, method, &cwd) {
        show_failure(&format!("Failed to switch account: {e}"));
        return;
    }
    if let Err(e) = config::save(&cfg) {
        ui::show_warning(&format!("Failed to save config: {e}"));
    }
    ui::show_success(&format!("Switched to account: {} ({method})", acc.name));
    if let Ok(url) = git::get_remote_url("origin", &cwd) {
        ui::show_info(&format!("origin → {url}"));
    }
}

fn select_or_cancel(title: &str, items: &[SelectorItem]) -> Option<usize> {
    match ui::run_selector(title, items) {
        Err(e) => {
            show_failure(&format!("Selection error: {e}"));
            None
        }
        Ok(None) => {
            ui::show_info("Cancelled");
            None
        }
        Ok(Some(i)) => Some(i),
    }
}

pub fn run_add_account(cfg: &mut AppConfig) {
    ui::show_section("Add Account");
    let name = ui::prompt("Account label (e.g., work, personal)")
        .trim()
        .to_string();
    if name.is_empty() {
        show_failure("Account name is required");
        return;
    }
    let accounts_snapshot = cfg.accounts.clone();
    let validator = acct::DuplicateValidator::new(&accounts_snapshot);
    if validator.check_name_duplicate(&name) {
        show_failure(&format!("Account with name '{name}' already exists"));
        return;
    }
    let git_user_name = ui::prompt("Git user.name (optional)");
    let git_email = ui::prompt("Git user.email (optional)");
    let platform_items = [
        SelectorItem::new(
            format!("{} GitHub", acct::ICON_GITHUB),
            "github.com",
            acct::PLATFORM_GITHUB,
        ),
        SelectorItem::new(
            format!("{} GitLab", acct::ICON_GITLAB),
            "gitlab.com",
            acct::PLATFORM_GITLAB,
        ),
        SelectorItem::new(
            format!("{} Bitbucket", acct::ICON_BITBUCKET),
            "bitbucket.org",
            acct::PLATFORM_BITBUCKET,
        ),
        SelectorItem::new(
            format!("{} Gitea", acct::ICON_GITEA),
            "Self-hosted Gitea",
            acct::PLATFORM_GITEA,
        ),
        SelectorItem::new(
            format!("{} Codeberg", acct::ICON_CODEBERG),
            "codeberg.org",
            acct::PLATFORM_CODEBERG,
        ),
        SelectorItem::new(
            format!("{} Other", acct::ICON_OTHER),
            "Other Git platform",
            acct::PLATFORM_OTHER,
        ),
    ];
    let Some(pi) = select_or_cancel("Select Platform", &platform_items) else {
        return;
    };
    let platform_type = platform_items[pi].value.clone();
    let Some(custom_domain) = prompt_domain(&platform_type, "") else {
        return;
    };
    let method_items = [
        SelectorItem::new("🔑 SSH only", "Use SSH key authentication", "1"),
        SelectorItem::new("🔐 Token only", "Use Personal Access Token", "2"),
        SelectorItem::new("🔑🔐 Both", "Configure both SSH and Token", "3"),
    ];
    let Some(mi) = select_or_cancel("Select Authentication Method", &method_items) else {
        return;
    };
    let choice = method_items[mi].value.clone();
    let mut acc = Account {
        name: name.clone(),
        git_user_name,
        git_email: git_email.clone(),
        platform: Some(PlatformConfig {
            kind: platform_type.clone(),
            domain: custom_domain,
            ..Default::default()
        }),
        ..Default::default()
    };
    let default_key = format!("~/.ssh/id_ed25519_{name}");
    let default_alias = format!("{platform_type}-{name}");
    if choice == "1" || choice == "3" {
        let keys = ssh::list_private_keys().unwrap_or_default();
        if !keys.is_empty() {
            println!();
            ui::show_info("Existing SSH keys found. Select one or enter a new path:");
            let mut key_items: Vec<SelectorItem> = keys
                .iter()
                .map(|k| SelectorItem::new(k.clone(), "", k.clone()))
                .collect();
            key_items.push(SelectorItem::new(
                "📝 Enter custom path",
                "Type a new SSH key path",
                "__custom__",
            ));
            let Some(ki) = select_or_cancel("Select SSH Key", &key_items) else {
                return;
            };
            let selected = key_items[ki].value.clone();
            if selected != "__custom__" {
                if let Some(c) = validator.check_ssh_key_duplicate(&selected) {
                    ui::show_warning(&format!("SSH key is already used by account '{}'", c.name));
                    if !ui::confirm("Continue anyway?") {
                        ui::show_info("Cancelled");
                        return;
                    }
                }
                acc.ssh = Some(SshConfig {
                    key_path: selected,
                    host_alias: ui::prompt_with_default("SSH host alias", &default_alias),
                });
            } else {
                acc.ssh = Some(SshConfig {
                    key_path: ui::prompt_with_default("SSH key path", &default_key),
                    host_alias: ui::prompt_with_default("SSH host alias", &default_alias),
                });
            }
        } else {
            acc.ssh = Some(SshConfig {
                key_path: ui::prompt_with_default("SSH key path", &default_key),
                host_alias: ui::prompt_with_default("SSH host alias", &default_alias),
            });
        }
    }
    if let Some(s) = acc.ssh.as_mut() {
        s.key_path = s.key_path.trim().to_string();
        if s.key_path.is_empty() {
            show_failure("SSH key path is required");
            return;
        }
        let comment = if git_email.is_empty() {
            name.clone()
        } else {
            git_email.clone()
        };
        if !ensure_key_exists(&s.key_path, &comment) {
            return;
        }
    }
    if choice == "2" || choice == "3" {
        let username = ui::prompt(&format!(
            "{} username",
            acct::get_platform_name(&platform_type)
        ));
        if username.is_empty() {
            show_failure("Username is required for token authentication");
            return;
        }
        if let Some(c) = validator.check_token_duplicate(&username, &platform_type) {
            ui::show_warning(&format!(
                "Token username '{username}' is already used by account '{}' on {platform_type}",
                c.name
            ));
            if !ui::confirm("Continue anyway?") {
                ui::show_info("Cancelled");
                return;
            }
        }
        let token = ui::prompt_password("Personal Access Token");
        if token.is_empty() {
            show_failure("Token is required for token authentication");
            return;
        }
        acc.token = Some(TokenConfig { username, token });
    }
    if !git_email.is_empty() {
        if let Some(c) = validator.check_email_duplicate(&git_email, &platform_type) {
            ui::show_warning(&format!(
                "Email '{git_email}' is already used by account '{}' on {platform_type}",
                c.name
            ));
        }
    }
    if let Err(e) = Manager::new(cfg).add(acc) {
        show_failure(&format!("Failed to add account: {e}"));
        return;
    }
    if let Err(e) = config::save(cfg) {
        show_failure(&format!("Failed to save config: {e}"));
        return;
    }
    ui::show_success(&format!("Account '{name}' added successfully"));
}

pub fn find_account_index(cfg: &AppConfig, name: &str) -> Option<usize> {
    cfg.accounts.iter().position(|a| eq_fold(&a.name, name))
}

fn account_items(cfg: &AppConfig) -> Vec<SelectorItem> {
    cfg.accounts
        .iter()
        .map(|a| SelectorItem::new(a.name.clone(), a.git_email.clone(), a.name.clone()))
        .collect()
}

/// The preselected account, or one picked interactively.
fn pick(cfg: &AppConfig, preselect: Option<&str>, title: &str) -> Option<usize> {
    match preselect {
        Some(p) if !p.is_empty() => {
            let idx = find_account_index(cfg, p);
            if idx.is_none() {
                show_failure(&format!("Account '{p}' not found"));
            }
            idx
        }
        _ => select_or_cancel(title, &account_items(cfg)),
    }
}

pub fn run_edit_account(cfg: &mut AppConfig, preselect: Option<&str>) {
    if cfg.accounts.is_empty() {
        ui::show_warning("No accounts to edit");
        return;
    }
    let Some(idx) = pick(cfg, preselect, "Select Account to Edit") else {
        return;
    };
    println!();
    let old_name = cfg.accounts[idx].name.clone();
    let new_name = ui::prompt_with_default("Account label", &old_name)
        .trim()
        .to_string();
    if new_name.is_empty() {
        show_failure("Account name is required");
        return;
    }
    if !eq_fold(&new_name, &old_name) && find_account_index(cfg, &new_name).is_some() {
        show_failure(&format!("Account with name '{new_name}' already exists"));
        return;
    }
    if new_name != old_name {
        for h in cfg.health_checks.iter_mut() {
            if eq_fold(&h.account_name, &old_name) {
                h.account_name = new_name.clone();
            }
        }
    }
    let acc = &mut cfg.accounts[idx];
    acc.name = new_name;
    acc.git_user_name = ui::prompt_with_default("Git user.name", &acc.git_user_name)
        .trim()
        .to_string();
    acc.git_email = ui::prompt_with_default("Git user.email", &acc.git_email)
        .trim()
        .to_string();
    let platform_type = acc.platform_type();
    if platform_allows_domain(&platform_type) {
        let current = acc
            .platform
            .as_ref()
            .map(|p| p.domain.clone())
            .unwrap_or_default();
        let Some(domain) = prompt_domain(&platform_type, &current) else {
            return;
        };
        acc.platform
            .get_or_insert_with(|| PlatformConfig {
                kind: platform_type.clone(),
                ..Default::default()
            })
            .domain = domain;
    }
    if let Some(old_key) = acc.ssh.as_ref().map(|s| s.key_path.clone()) {
        let key_path = ui::prompt_with_default("SSH key path", &old_key)
            .trim()
            .to_string();
        if key_path.is_empty() {
            show_failure("SSH key path is required");
            return;
        }
        if key_path != old_key {
            if !ensure_key_exists(&key_path, &acc.name) {
                return;
            }
            ui::show_info("Repositories already switched to this account keep the old key until you run 'ghox switch' in them again");
        }
        if let Some(s) = acc.ssh.as_mut() {
            s.key_path = key_path;
        }
    }
    if let Some(t) = acc.token.as_mut() {
        let username = ui::prompt_with_default("Token username", &t.username)
            .trim()
            .to_string();
        if !username.is_empty() {
            t.username = username;
        }
        let token = ui::prompt_password("New token (leave empty to keep the current one)");
        if !token.is_empty() {
            t.token = token;
        }
    }
    let name = acc.name.clone();
    if let Err(e) = config::save(cfg) {
        show_failure(&format!("Failed to save config: {e}"));
        return;
    }
    ui::show_success(&format!("Account '{name}' updated"));
}

pub fn run_remove_account(cfg: &mut AppConfig, preselect: Option<&str>) {
    if cfg.accounts.is_empty() {
        ui::show_warning("No accounts to remove");
        return;
    }
    let Some(idx) = pick(cfg, preselect, "Select Account to Remove") else {
        return;
    };
    let acc = cfg.accounts[idx].clone();
    println!();
    let skip = REMOVE_SKIP_CONFIRM.load(Ordering::SeqCst);
    if !skip && !ui::stdin_is_terminal() {
        show_failure(&format!(
            "Not removing '{}': no terminal to confirm (pass --yes)",
            acc.name
        ));
        return;
    }
    if !skip && !ui::confirm(&format!("Remove account '{}'?", acc.name)) {
        ui::show_info("Cancelled");
        return;
    }
    if let Err(e) = Manager::new(cfg).remove(&acc.name) {
        show_failure(&format!("Failed to remove account: {e}"));
        return;
    }
    cfg.health_checks
        .retain(|h| !eq_fold(&h.account_name, &acc.name));
    if let Err(e) = config::save(cfg) {
        show_failure(&format!("Failed to save config: {e}"));
        return;
    }
    ui::show_success(&format!("Account '{}' removed", acc.name));
    if let Some(t) = &acc.token {
        let host = git::host_without_port(&get_platform_info(&acc).host);
        match git::remove_credential(&t.username, &host) {
            Err(e) => ui::show_warning(&format!(
                "Could not remove stored credential for {host}: {e}"
            )),
            Ok(true) => ui::show_info(&format!(
                "Removed stored token for {}@{host} from ~/.git-credentials",
                t.username
            )),
            Ok(false) => {}
        }
    }
}
