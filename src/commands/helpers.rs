//! Port of `commands/helpers.go`: platform info and connection tests.

use super::{set_exit_status, show_failure};
use crate::config::Account;
use crate::{git, platform, ssh, ui};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    pub host: String,
    pub name: String,
    pub icon: String,
    pub kind: String,
    pub keys_url: String,
    pub token_url: String,
}

/// Where an account's keys and tokens are managed.
pub fn get_platform_info(acc: &Account) -> PlatformInfo {
    let mut info = PlatformInfo {
        host: "github.com".into(),
        name: "GitHub".into(),
        icon: "🐙".into(),
        kind: "github".into(),
        keys_url: "https://github.com/settings/keys".into(),
        token_url: "https://github.com/settings/tokens".into(),
    };
    let Some(p) = &acc.platform else { return info };
    info.kind = p.kind.clone();
    let set =
        |info: &mut PlatformInfo, host: &str, name: &str, icon: &str, keys: &str, token: &str| {
            if !host.is_empty() {
                info.host = host.into();
            }
            info.name = name.into();
            info.icon = icon.into();
            if !keys.is_empty() {
                info.keys_url = keys.into();
                info.token_url = token.into();
            }
        };
    match p.kind.as_str() {
        "gitlab" => set(
            &mut info,
            "gitlab.com",
            "GitLab",
            "🦊",
            "https://gitlab.com/-/profile/keys",
            "https://gitlab.com/-/profile/personal_access_tokens",
        ),
        "bitbucket" => set(
            &mut info,
            "bitbucket.org",
            "Bitbucket",
            "🪣",
            "https://bitbucket.org/account/settings/ssh-keys/",
            "https://bitbucket.org/account/settings/app-passwords/",
        ),
        "gitea" => set(&mut info, "", "Gitea", "🍵", "", ""),
        "codeberg" => set(
            &mut info,
            "codeberg.org",
            "Codeberg",
            "🏔️",
            "https://codeberg.org/user/settings/keys",
            "https://codeberg.org/user/settings/applications",
        ),
        _ => {}
    }
    let domain = git::normalize_host(&p.domain);
    if !domain.is_empty() {
        info.host = domain.clone();
        let base = format!("https://{domain}");
        match p.kind.as_str() {
            "gitlab" => {
                info.keys_url = format!("{base}/-/profile/keys");
                info.token_url = format!("{base}/-/profile/personal_access_tokens");
            }
            "gitea" | "codeberg" => {
                info.keys_url = format!("{base}/user/settings/keys");
                info.token_url = format!("{base}/user/settings/applications");
            }
            _ => {
                info.keys_url = base.clone();
                info.token_url = base;
            }
        }
    } else if p.kind == "gitea" || p.kind == "other" {
        info.keys_url = "your server's settings page".into();
        info.token_url = "your server's settings page".into();
    }
    info
}

pub fn expand_key_path(p: &str) -> String {
    platform::expand_path(p)
}

fn key_missing(path: &str) -> bool {
    matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

pub fn test_account_ssh(acc: &Account, show_details: bool) -> bool {
    let Some(s) = &acc.ssh else {
        ui::show_warning("Account has no SSH configuration");
        return false;
    };
    let p = get_platform_info(acc);
    test_key(
        &s.key_path,
        &p.host,
        &format!("{} {} ({})", p.icon, p.name, p.host),
        &p.name,
        Some(&p.keys_url),
        show_details,
    )
}

/// Shared by `test_account_ssh` and `test_ssh_key_direct`.
fn test_key(
    key_path: &str,
    host: &str,
    host_label: &str,
    add_to: &str,
    keys_url: Option<&str>,
    show_details: bool,
) -> bool {
    let expanded = expand_key_path(key_path);
    if key_missing(&expanded) {
        show_failure(&format!("SSH key not found: {key_path}"));
        return false;
    }
    let fixed = ssh::fix_all_key_permissions();
    if fixed > 0 && show_details {
        ui::show_success(&format!("Fixed permissions for {fixed} SSH key(s)"));
    }
    if show_details {
        println!();
        ui::show_info(&format!("🔑 Using key: {key_path}"));
        ui::show_info(&format!("🌐 Host: {host_label}"));
        println!();
    }
    let mut spinner = ui::Spinner::new("Testing SSH connection...");
    spinner.start();
    let (ok, msg) = ssh::test_connection_with_key(host, &expanded);
    if ok {
        spinner.stop_with_success("SSH connection test passed!");
        if show_details {
            ui::show_success(&format!("Authenticated successfully to {host}"));
        }
        return true;
    }
    spinner.stop_with_error("SSH connection test failed!");
    set_exit_status(1);
    if show_details {
        println!();
        ui::show_warning(&format!("Make sure your SSH key is added to {add_to}:"));
        ui::show_info(&format!("1. Copy your public key: cat {key_path}.pub"));
        match keys_url {
            Some(u) => ui::show_info(&format!("2. Add it at: {u}")),
            None => ui::show_info("2. Add it to your Git service settings"),
        }
        if !msg.is_empty() {
            println!();
            println!("{}", ui::muted(&format!("Details: {msg}")));
        }
    }
    false
}

pub fn test_account_token(acc: &Account, show_details: bool) -> bool {
    let Some(t) = &acc.token else {
        ui::show_warning("Account has no token configuration");
        return false;
    };
    let p = get_platform_info(acc);
    let mut spinner = ui::Spinner::new("Testing token authentication...");
    spinner.start();
    let (domain, api_url) = match &acc.platform {
        Some(pc) => (pc.domain.clone(), pc.api_url.clone()),
        None => (String::new(), String::new()),
    };
    let (ok, msg) =
        git::test_token_auth_for_platform(&p.kind, &domain, &api_url, &t.username, &t.token);
    if ok {
        spinner.stop_with_success("Token authentication test passed!");
        if show_details {
            ui::show_info(&format!("Successfully authenticated as {}", t.username));
        }
        return true;
    }
    spinner.stop_with_error("Token authentication failed!");
    set_exit_status(1);
    if show_details {
        ui::show_warning("Please check:");
        ui::show_info("• Token has not expired");
        ui::show_info("• Token has correct permissions (repo access)");
        ui::show_info("• Username is correct");
        ui::show_info(&format!("Create a new token at: {}", p.token_url));
        if !msg.is_empty() {
            println!("{}", ui::muted(&format!("Details: {msg}")));
        }
    }
    false
}

pub fn test_ssh_key_direct(key_path: &str, host: &str, show_details: bool) -> bool {
    test_key(key_path, host, host, host, None, show_details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PlatformConfig;

    fn acc(kind: &str, domain: &str) -> Account {
        Account {
            name: "a".into(),
            platform: Some(PlatformConfig {
                kind: kind.into(),
                domain: domain.into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn platform_urls() {
        let i = get_platform_info(&Account::default());
        assert_eq!(
            (i.host.as_str(), i.keys_url.as_str()),
            ("github.com", "https://github.com/settings/keys")
        );
        let i = get_platform_info(&acc("gitlab", "https://Git.Corp/"));
        assert_eq!(
            (i.host.as_str(), i.token_url.as_str()),
            (
                "git.corp",
                "https://git.corp/-/profile/personal_access_tokens"
            )
        );
        let i = get_platform_info(&acc("gitea", ""));
        assert_eq!(
            (i.host.as_str(), i.keys_url.as_str(), i.icon.as_str()),
            ("github.com", "your server's settings page", "🍵")
        );
        let i = get_platform_info(&acc("other", "git.x:2222"));
        assert_eq!(
            (i.host.as_str(), i.keys_url.as_str()),
            ("git.x:2222", "https://git.x:2222")
        );
    }
}
