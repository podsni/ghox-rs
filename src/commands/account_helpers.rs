//! Port of `commands/account_helpers.go`.

use super::show_failure;
use crate::account as acct;
use crate::{git, platform, ssh, ui};

pub fn platform_needs_domain(platform_type: &str) -> bool {
    platform_type == acct::PLATFORM_GITEA || platform_type == acct::PLATFORM_OTHER
}

pub fn platform_allows_domain(platform_type: &str) -> bool {
    platform_needs_domain(platform_type) || platform_type == acct::PLATFORM_GITLAB
}

/// Asks for a custom domain and normalizes it; None when invalid or a
/// required domain was left empty.
pub fn prompt_domain(platform_type: &str, current: &str) -> Option<String> {
    let input = if platform_needs_domain(platform_type) {
        if !current.is_empty() {
            ui::prompt_with_default("Custom domain", current)
        } else {
            ui::prompt("Custom domain (e.g., git.company.com)")
        }
    } else if platform_type == acct::PLATFORM_GITLAB {
        ui::prompt_with_default("Self-hosted GitLab domain (empty = gitlab.com)", current)
    } else {
        return Some(String::new());
    };
    let domain = git::normalize_host(&input);
    if domain.is_empty() {
        if platform_needs_domain(platform_type) {
            show_failure("A custom domain is required for this platform");
            return None;
        }
        return Some(String::new());
    }
    if let Err(e) = git::validate_host(&domain) {
        show_failure(&format!("Invalid domain: {e}"));
        return None;
    }
    if domain != input.trim() {
        ui::show_info(&format!("Using domain: {domain}"));
    }
    Some(domain)
}

/// Offers to generate a key when it doesn't exist; false only when generation failed.
pub fn ensure_key_exists(key_path: &str, comment: &str) -> bool {
    let expanded = platform::expand_path(key_path);
    if platform::file_exists(&expanded) {
        return true;
    }
    ui::show_warning(&format!("SSH key not found: {expanded}"));
    if !ui::confirm("Generate a new ed25519 key there now?") {
        ui::show_info("Create it later with 'ghox ssh generate' before switching to this account");
        return true;
    }
    if let Err(e) = ssh::generate_key(&expanded, comment) {
        show_failure(&format!("Failed to generate SSH key: {e}"));
        return false;
    }
    ui::show_success(&format!("SSH key generated: {expanded}"));
    show_public_key(&expanded);
    true
}

pub fn show_public_key(private_key_path: &str) {
    let Ok(data) = std::fs::read(format!("{private_key_path}.pub")) else {
        return;
    };
    println!();
    ui::show_info("Public key (add it to your account's SSH keys):");
    println!("{}", String::from_utf8_lossy(&data).trim());
    println!();
}
