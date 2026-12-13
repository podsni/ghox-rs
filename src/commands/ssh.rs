//! Port of `commands/ssh.go`: `ssh`, `global-ssh` and `test`.

use super::account::find_account_index;
use super::account_helpers::show_public_key;
use super::{
    expand_key_path, get_platform_info, load_config_or_exit, set_exit_status, show_failure,
    test_account_ssh, test_account_token, test_ssh_key_direct,
};
use crate::cli::{Args, Cmd};
use crate::config::{self, Account, AppConfig, SshConfig};
use crate::ui::{self, SelectorItem};
use crate::{git, gopath, platform, ssh};

pub fn new_global_ssh_cmd() -> Cmd {
    Cmd::new("global-ssh")
        .short("Switch SSH globally")
        .long("Change global SSH configuration for github.com or other platforms")
        .run(|_| run_switch_global_ssh(&mut load_config_or_exit()))
}

pub fn new_test_cmd() -> Cmd {
    Cmd::new("test [account]")
        .short("Test SSH/Token connection")
        .long("Test SSH key and/or token authentication for an account.\nWith an account name every configured method is tested without prompts.")
        .example("  ghox test\n  ghox test work")
        .args(Args::Max(1))
        .run(|inv| {
            let mut cfg = load_config_or_exit();
            match inv.args.first() {
                Some(name) => run_test_account(&cfg, name),
                None => run_test_connection(&mut cfg),
            }
        })
}

fn run_test_account(cfg: &AppConfig, name: &str) {
    let Some(idx) = find_account_index(cfg, name) else {
        show_failure(&format!("Account '{name}' not found"));
        return;
    };
    let acc = &cfg.accounts[idx];
    ui::show_section(&format!("Test Connection: {}", acc.name));
    if acc.ssh.is_none() && acc.token.is_none() {
        show_failure("Account has neither an SSH key nor a token configured");
        return;
    }
    if acc.ssh.is_some() {
        test_account_ssh(acc, true);
    }
    if acc.token.is_some() {
        if acc.ssh.is_some() {
            println!();
        }
        test_account_token(acc, true);
    }
}

pub fn new_ssh_cmd() -> Cmd {
    Cmd::new("ssh")
        .short("SSH key management")
        .run(|_| run_ssh_menu(&mut load_config_or_exit()))
        .sub(
            Cmd::new("generate [account]")
                .short("Generate a new SSH key for an account")
                .example("  ghox ssh generate\n  ghox ssh generate work")
                .args(Args::Max(1))
                .run(|inv| run_generate_ssh_key(&mut load_config_or_exit(), &inv.args)),
        )
        .sub(
            Cmd::new("import [account] [source-key]")
                .short("Import an existing SSH private key into ~/.ssh for an account")
                .example("  ghox ssh import\n  ghox ssh import work /media/usb/id_ed25519")
                .args(Args::Max(2))
                .run(|inv| run_import_ssh_key(&mut load_config_or_exit(), &inv.args)),
        )
        .sub(
            Cmd::new("test")
                .short("Test SSH connection")
                .run(|_| run_test_connection(&mut load_config_or_exit())),
        )
        .sub(
            Cmd::new("global")
                .short("Switch SSH globally")
                .run(|_| run_switch_global_ssh(&mut load_config_or_exit())),
        )
        .sub(
            Cmd::new("list")
                .short("List SSH keys")
                .run(|_| run_list_ssh_keys()),
        )
}

pub fn run_ssh_menu(cfg: &mut AppConfig) {
    let items = [
        SelectorItem::new(
            "🔑 Generate SSH key",
            "Create a new Ed25519 SSH key pair",
            "generate",
        ),
        SelectorItem::new(
            "📥 Import SSH key",
            "Import an existing private key",
            "import",
        ),
        SelectorItem::new(
            "🌐 Switch SSH globally",
            "Set default SSH key for github.com",
            "global",
        ),
        SelectorItem::new("🧪 Test connection", "Test SSH authentication", "test"),
        SelectorItem::new("📋 List SSH keys", "Show all SSH keys in ~/.ssh", "list"),
        SelectorItem::new("🔙 Back", "Return to main menu", "back"),
    ];
    let Ok(Some(idx)) = ui::run_selector("SSH Management", &items) else {
        return;
    };
    match items[idx].value.as_str() {
        "generate" => run_generate_ssh_key(cfg, &[]),
        "import" => run_import_ssh_key(cfg, &[]),
        "global" => run_switch_global_ssh(cfg),
        "test" => run_test_connection(cfg),
        "list" => run_list_ssh_keys(),
        _ => {}
    }
}

fn pick_account(cfg: &AppConfig, title: &str, args: &[String]) -> Option<usize> {
    if let Some(name) = args.first().filter(|a| !a.is_empty()) {
        let idx = find_account_index(cfg, name);
        if idx.is_none() {
            show_failure(&format!("Account '{name}' not found"));
        }
        return idx;
    }
    let items: Vec<SelectorItem> = cfg
        .accounts
        .iter()
        .map(|a| {
            let desc = a
                .ssh
                .as_ref()
                .map(|s| s.key_path.clone())
                .unwrap_or_else(|| "No SSH configured".into());
            SelectorItem::new(a.name.clone(), desc, a.name.clone())
        })
        .collect();
    match ui::run_selector(title, &items) {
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

fn run_generate_ssh_key(cfg: &mut AppConfig, args: &[String]) {
    if cfg.accounts.is_empty() {
        show_failure("No accounts configured. Add an account first ('ghox add').");
        return;
    }
    let Some(idx) = pick_account(cfg, "Select Account for SSH Key Generation", args) else {
        return;
    };
    let acc = &mut cfg.accounts[idx];
    if acc.ssh.is_none() {
        let key_path =
            ui::prompt_with_default("SSH key path", &format!("~/.ssh/id_ed25519_{}", acc.name))
                .trim()
                .to_string();
        acc.ssh = Some(SshConfig {
            key_path,
            host_alias: String::new(),
        });
        if acc.ssh.as_ref().is_some_and(|s| s.key_path.is_empty()) {
            show_failure("SSH key path is required");
            return;
        }
    }
    generate_key_for_account(cfg, idx);
}

fn generate_key_for_account(cfg: &AppConfig, idx: usize) {
    let acc = &cfg.accounts[idx];
    let key_path = acc
        .ssh
        .as_ref()
        .map(|s| s.key_path.clone())
        .unwrap_or_default();
    let comment = [&acc.git_email, &acc.git_user_name, &acc.name]
        .into_iter()
        .find(|s| !s.is_empty())
        .cloned()
        .unwrap_or_default();
    println!();
    let mut spinner = ui::Spinner::new("Generating SSH key...");
    spinner.start();
    if let Err(e) = ssh::generate_key(&key_path, &comment) {
        spinner.stop_with_error(&format!("Failed to generate key: {e}"));
        set_exit_status(1);
        return;
    }
    spinner.stop_with_success(&format!("Generated SSH key: {key_path}"));
    if let Err(e) = config::save(cfg) {
        ui::show_warning(&format!("Failed to save config: {e}"));
    }
    show_public_key(&expand_key_path(&key_path));
    ui::show_info(&format!("Add it at: {}", get_platform_info(acc).keys_url));
}

fn key_items(keys: &[String]) -> Vec<SelectorItem> {
    keys.iter()
        .map(|k| SelectorItem::new(k.clone(), "", k.clone()))
        .collect()
}

fn run_import_ssh_key(cfg: &mut AppConfig, args: &[String]) {
    if cfg.accounts.is_empty() {
        show_failure("No accounts configured. Add an account first ('ghox add').");
        return;
    }
    let Some(idx) = pick_account(cfg, "Select Account for SSH Key Import", args) else {
        return;
    };
    let existing = ssh::list_private_keys().unwrap_or_default();
    let src = if let Some(s) = args.get(1) {
        s.clone()
    } else if !existing.is_empty() {
        let mut items = key_items(&existing);
        items.push(SelectorItem::new(
            "📝 Enter custom path",
            "Type a new SSH key path",
            "__custom__",
        ));
        let Ok(Some(ki)) = ui::run_selector("Select Source SSH Key", &items) else {
            ui::show_info("Cancelled");
            return;
        };
        if items[ki].value == "__custom__" {
            ui::prompt("Source private key path")
        } else {
            items[ki].value.clone()
        }
    } else {
        ui::prompt("Source private key path")
    };
    if src.is_empty() {
        show_failure("Source path is required");
        return;
    }
    if !platform::file_exists(&expand_key_path(&src)) {
        show_failure(&format!("Source key not found: {src}"));
        return;
    }
    let acc_name = cfg.accounts[idx].name.clone();
    let dest_name = gopath::base(&ui::prompt_with_default(
        "Destination filename",
        &format!("id_ed25519_{acc_name}"),
    ));
    if dest_name == "." || dest_name == ".." || dest_name == "/" {
        show_failure("Invalid destination filename");
        return;
    }
    let dest = format!("~/.ssh/{dest_name}");
    if std::fs::metadata(expand_key_path(&dest)).is_ok()
        && !ui::confirm(&format!("{dest} already exists. Overwrite it?"))
    {
        ui::show_info("Cancelled");
        return;
    }
    if let Err(e) = ssh::import_key(&src, &dest) {
        show_failure(&format!("Failed to import key: {e}"));
        return;
    }
    let acc = &mut cfg.accounts[idx];
    acc.ssh.get_or_insert_with(SshConfig::default).key_path = dest.clone();
    let acc: Account = acc.clone();
    let host = git::host_without_port(&get_platform_info(&acc).host);
    if ui::confirm(&format!(
        "Also make it the default key for every repository on {host} (~/.ssh/config)?"
    )) {
        match ssh::ensure_config_block(&host, &dest, &host) {
            Err(e) => ui::show_warning(&format!("Failed to configure SSH: {e}")),
            Ok(()) => ui::show_success(&format!("Set as default Host {host}")),
        }
    }
    if let Err(e) = config::save(cfg) {
        ui::show_warning(&format!("Failed to save config: {e}"));
    }
    ui::show_success(&format!("Imported SSH key: {dest}"));
    if let Ok(pub_path) = ssh::ensure_public_key(&dest) {
        ui::show_info(&format!("Public key: {pub_path}"));
    }
    if ui::confirm("Test SSH connection now?") {
        let host = get_platform_info(&acc).host;
        let expanded = expand_key_path(&dest);
        let fixed = ssh::fix_all_key_permissions();
        if fixed > 0 {
            ui::show_info(&format!("Fixed permissions for {fixed} SSH key(s)"));
        }
        ui::show_info(&format!("Testing with key: {dest}"));
        let mut spinner = ui::Spinner::new(&format!("Testing SSH connection to {host}..."));
        spinner.start();
        let (ok, msg) = ssh::test_connection_with_key(&host, &expanded);
        if ok {
            spinner.stop_with_success(&format!("SSH: {msg}"));
        } else {
            spinner.stop_with_error(&format!("SSH: {msg}"));
            set_exit_status(1);
            ui::show_warning("Make sure your SSH key is added to your Git service:");
            ui::show_info(&format!("1. Copy your public key: cat {dest}.pub"));
            ui::show_info("2. Add it to your Git service settings");
        }
    }
}

fn key_missing(path: &str) -> bool {
    matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn platform_name(acc: &Account) -> (&'static str, &'static str) {
    match acc.platform.as_ref().map(|p| p.kind.as_str()) {
        Some("gitlab") => ("GitLab", "🦊"),
        Some("bitbucket") => ("Bitbucket", "🪣"),
        Some("gitea") => ("Gitea", "🍵"),
        Some("codeberg") => ("Codeberg", "🏔️"),
        _ => ("GitHub", "🐙"),
    }
}

/// Offers `test` after a global change; shared by both branches of global-ssh.
fn offer_test(
    test_host: &str,
    key_label: &str,
    key_path: &str,
    spinner_msg: &str,
    add_to: &str,
    keys_url: &str,
) {
    if !ui::confirm("Test SSH connection now?") {
        return;
    }
    let fixed = ssh::fix_all_key_permissions();
    if fixed > 0 {
        ui::show_info(&format!("Fixed permissions for {fixed} SSH key(s)"));
    }
    ui::show_info(&format!("Testing with key: {key_label}"));
    let mut spinner = ui::Spinner::new(spinner_msg);
    spinner.start();
    let (ok, msg) = ssh::test_connection_with_key(test_host, key_path);
    if ok {
        spinner.stop_with_success(&format!("SSH: {msg}"));
    } else {
        spinner.stop_with_error(&format!("SSH: {msg}"));
        set_exit_status(1);
        ui::show_warning(&format!("Make sure your SSH key is added to {add_to}:"));
        ui::show_info(&format!("1. Copy your public key: cat {key_label}.pub"));
        ui::show_info(&format!("2. Add it at: {keys_url}"));
    }
}

pub fn run_switch_global_ssh(cfg: &mut AppConfig) {
    if cfg.accounts.is_empty() {
        ui::show_warning("No accounts configured");
        return;
    }
    let ssh_accounts: Vec<Account> = cfg
        .accounts
        .iter()
        .filter(|a| a.ssh.is_some())
        .cloned()
        .collect();
    if ssh_accounts.is_empty() {
        let keys = ssh::list_private_keys().unwrap_or_default();
        if keys.is_empty() {
            ui::show_warning("No SSH keys found");
            return;
        }
        let Ok(Some(idx)) =
            ui::run_selector("Select default SSH key for github.com", &key_items(&keys))
        else {
            return;
        };
        let key = &keys[idx];
        if let Err(e) = ssh::ensure_config_block("github.com", key, "github.com") {
            show_failure(&format!("Failed to configure SSH: {e}"));
            return;
        }
        ui::show_success(&format!("Set global SSH to: {key}"));
        offer_test(
            "github.com",
            key,
            key,
            "Testing SSH connection to github.com...",
            "GitHub",
            "https://github.com/settings/keys",
        );
        return;
    }
    let items: Vec<SelectorItem> = ssh_accounts
        .iter()
        .map(|a| {
            let key = a
                .ssh
                .as_ref()
                .map(|s| s.key_path.as_str())
                .unwrap_or_default();
            SelectorItem::new(
                a.name.clone(),
                format!("{} • {key}", platform_name(a).0),
                a.name.clone(),
            )
        })
        .collect();
    let idx = match ui::run_selector("Select Account for Global SSH", &items) {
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
    let acc = &ssh_accounts[idx];
    let p = get_platform_info(acc);
    let ssh_host = p.host.clone();
    let host = git::host_without_port(&ssh_host);
    let key_path = acc
        .ssh
        .as_ref()
        .map(|s| s.key_path.clone())
        .unwrap_or_default();
    let expanded = expand_key_path(&key_path);
    if key_missing(&expanded) {
        if !ui::confirm(&format!("SSH key not found at {key_path}. Generate now?")) {
            ui::show_info("Aborted");
            return;
        }
        let mut comment = if acc.git_email.is_empty() {
            acc.git_user_name.clone()
        } else {
            acc.git_email.clone()
        };
        if comment.is_empty() {
            comment = format!("{}@{}", acc.name, acc.platform_type());
        }
        let mut spinner = ui::Spinner::new("Generating SSH key...");
        spinner.start();
        if let Err(e) = ssh::generate_key(&key_path, &comment) {
            spinner.stop_with_error(&format!("Failed to generate key: {e}"));
            set_exit_status(1);
            return;
        }
        spinner.stop_with_success(&format!("Generated SSH key: {key_path}"));
    }
    println!();
    if let Err(e) = ssh::ensure_config_block(&host, &key_path, &host) {
        show_failure(&format!("Failed to configure SSH: {e}"));
        return;
    }
    ui::show_success(&format!(
        "Updated ~/.ssh/config → Host {} {} ({host}) using: {key_path}",
        p.icon, p.name
    ));
    offer_test(
        &ssh_host,
        &key_path,
        &expanded,
        &format!("Testing SSH connection to {} ({host})...", p.name),
        &p.name,
        &p.keys_url,
    );
}

pub fn run_test_connection(cfg: &mut AppConfig) {
    ui::show_section("Test Connection");
    let fixed = ssh::fix_all_key_permissions();
    if fixed > 0 {
        ui::show_info(&format!("Fixed permissions for {fixed} SSH key(s)"));
    }
    if cfg.accounts.is_empty() {
        let keys = ssh::list_private_keys().unwrap_or_default();
        if keys.is_empty() {
            ui::show_warning("No accounts or SSH keys found");
            return;
        }
        ui::show_info("No accounts configured. Testing SSH keys directly...");
        test_ssh_key_directly(&keys);
        return;
    }
    let mut items = vec![SelectorItem::new(
        "🔑 Test SSH key directly",
        "Select any SSH key from ~/.ssh to test",
        "__direct__",
    )];
    for a in &cfg.accounts {
        let mut methods = Vec::new();
        if a.ssh.is_some() {
            methods.push("🔑 SSH");
        }
        if a.token.is_some() {
            methods.push("🔐 Token");
        }
        let (name, icon) = platform_name(a);
        items.push(SelectorItem::new(
            a.name.clone(),
            format!("{icon} {name} • {}", methods.join(", ")),
            a.name.clone(),
        ));
    }
    let idx = match ui::run_selector("Select Account to Test", &items) {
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
    if items[idx].value == "__direct__" {
        let keys = ssh::list_private_keys().unwrap_or_default();
        if keys.is_empty() {
            ui::show_warning("No SSH keys found in ~/.ssh");
            return;
        }
        test_ssh_key_directly(&keys);
        return;
    }
    let acc = cfg.accounts[idx - 1].clone();
    if acc.ssh.is_some() && acc.token.is_some() {
        let m = [
            SelectorItem::new("🔑 SSH", "Test SSH key authentication", "ssh"),
            SelectorItem::new("🔐 Token", "Test Personal Access Token", "token"),
            SelectorItem::new("🔄 Both", "Test both methods", "both"),
        ];
        let Ok(Some(mi)) = ui::run_selector("Test which authentication method?", &m) else {
            ui::show_info("Cancelled");
            return;
        };
        println!();
        match m[mi].value.as_str() {
            "ssh" => {
                test_account_ssh(&acc, true);
            }
            "token" => {
                test_account_token(&acc, true);
            }
            _ => {
                test_account_ssh(&acc, true);
                println!();
                test_account_token(&acc, true);
            }
        }
        return;
    }
    println!();
    if acc.ssh.is_some() {
        test_account_ssh(&acc, true);
    }
    if acc.token.is_some() {
        test_account_token(&acc, true);
    }
}

pub fn run_list_ssh_keys() {
    let keys = match ssh::list_private_keys() {
        Ok(k) => k,
        Err(e) => {
            show_failure(&format!("Failed to list SSH keys: {e}"));
            return;
        }
    };
    if keys.is_empty() {
        ui::show_warning("No SSH keys found in ~/.ssh");
        return;
    }
    ui::show_section("SSH Keys");
    for k in &keys {
        println!("  • {}", ui::accent(k));
    }
    println!();
    ui::show_info(&format!("Total: {} keys", keys.len()));
}

fn test_ssh_key_directly(keys: &[String]) {
    let Ok(Some(idx)) = ui::run_selector("Select SSH Key to Test", &key_items(keys)) else {
        ui::show_info("Cancelled");
        return;
    };
    let hosts = [
        SelectorItem::new("🐙 GitHub", "github.com", "github.com"),
        SelectorItem::new("🦊 GitLab", "gitlab.com", "gitlab.com"),
        SelectorItem::new("🪣 Bitbucket", "bitbucket.org", "bitbucket.org"),
        SelectorItem::new("🏔️ Codeberg", "codeberg.org", "codeberg.org"),
        SelectorItem::new("🌐 Custom", "Enter custom host", "__custom__"),
    ];
    let Ok(Some(hi)) = ui::run_selector("Select Host to Test", &hosts) else {
        ui::show_info("Cancelled");
        return;
    };
    let mut host = hosts[hi].value.clone();
    if host == "__custom__" {
        host = ui::prompt_with_default("Enter host", "github.com");
        if host.is_empty() {
            host = "github.com".into();
        }
    }
    test_ssh_key_direct(&keys[idx], &host, true);
}
