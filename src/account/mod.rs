//! Port of `internal/account`: account CRUD, switching, detection and health.

pub mod detect;
pub mod health;
pub mod platforms;
pub mod validator;

pub use detect::*;
pub use health::*;
pub use platforms::*;
pub use validator::*;

use crate::config::{Account, ActivityLogEntry, AppConfig};
use crate::{git, platform, ssh};

/// Maximum activity log entries kept in the config file.
pub const MAX_ACTIVITY_LOG_ENTRIES: usize = 500;

/// How a repository authenticates after a switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Ssh,
    Token,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Ssh => "ssh",
            Method::Token => "token",
        }
    }
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// UTC now in RFC 3339 with seconds, as Go's `time.RFC3339` prints it.
pub fn now_rfc3339() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Account operations over a loaded configuration.
pub struct Manager<'a> {
    pub cfg: &'a mut AppConfig,
}

impl<'a> Manager<'a> {
    pub fn new(cfg: &'a mut AppConfig) -> Self {
        Manager { cfg }
    }

    pub fn add(&mut self, mut account: Account) -> Result<(), String> {
        account.name = account.name.trim().to_string();
        if account.name.is_empty() {
            return Err("account name is required".into());
        }
        if self
            .cfg
            .accounts
            .iter()
            .any(|a| eq_fold(&a.name, &account.name))
        {
            return Err(format!(
                "account with name '{}' already exists",
                account.name
            ));
        }
        if let Some(p) = account.platform.as_mut() {
            if !p.domain.is_empty() {
                let domain = git::normalize_host(&p.domain);
                git::validate_host(&domain)?;
                p.domain = domain;
            }
        }
        self.cfg.accounts.push(account);
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        match self
            .cfg
            .accounts
            .iter()
            .position(|a| eq_fold(&a.name, name))
        {
            Some(i) => {
                self.cfg.accounts.remove(i);
                Ok(())
            }
            None => Err(format!("account '{name}' not found")),
        }
    }

    pub fn find(&self, name: &str) -> Option<&Account> {
        self.cfg.accounts.iter().find(|a| eq_fold(&a.name, name))
    }

    pub fn update(&mut self, name: &str, updated: Account) -> Result<(), String> {
        match self
            .cfg
            .accounts
            .iter_mut()
            .find(|a| eq_fold(&a.name, name))
        {
            Some(a) => {
                *a = updated;
                Ok(())
            }
            None => Err(format!("account '{name}' not found")),
        }
    }

    /// Points the repository at the account: identity, remote, and SSH key or token.
    pub fn switch(
        &mut self,
        account_name: &str,
        method: Method,
        repo_path: &str,
    ) -> Result<(), String> {
        let account = self
            .find(account_name)
            .cloned()
            .ok_or_else(|| format!("account '{account_name}' not found"))?;
        let repo_path = if repo_path.is_empty() { "." } else { repo_path };
        let remote_url = git::get_remote_url("origin", repo_path)
            .map_err(|e| format!("failed to get remote URL: {e}"))?;
        let repo_full_path = git::repo_path_from_url(&remote_url)
            .map_err(|e| format!("failed to parse remote URL: {e}"))?;
        let (platform_type, domain) = match &account.platform {
            Some(p) => (p.kind.clone(), p.domain.clone()),
            None => ("github".to_string(), String::new()),
        };
        match method {
            Method::Ssh => {
                let ssh_cfg = account
                    .ssh
                    .as_ref()
                    .ok_or_else(|| format!("account '{account_name}' has no SSH configuration"))?;
                let key_path = platform::expand_path(&ssh_cfg.key_path);
                ssh::set_key_permissions(&key_path)
                    .map_err(|e| format!("failed to set SSH key permissions: {e}"))?;
                if !platform::file_exists(&key_path) {
                    return Err(format!(
                        "SSH key not found: {key_path} (create it with 'ghox ssh generate')"
                    ));
                }
                // The key applies to this repository only; a "Host github.com"
                // entry would silently change every other repository's key.
                git::set_local_config(
                    "core.sshCommand",
                    &git::ssh_command_for_key(&key_path),
                    repo_path,
                )
                .map_err(|e| format!("failed to configure SSH key for repository: {e}"))?;
                let ssh_host = git::get_platform_ssh_host(&platform_type, &domain);
                let alias = ssh_cfg.host_alias.trim();
                if !alias.is_empty() && !alias.eq_ignore_ascii_case(&ssh_host) {
                    let host_only = match ssh_host.rfind(':') {
                        Some(i) => ssh_host[..i].to_string(),
                        None => ssh_host.clone(),
                    };
                    ssh::ensure_config_block(alias, &key_path, &host_only)
                        .map_err(|e| format!("failed to configure SSH host alias: {e}"))?;
                }
                let url = git::build_remote_url(&platform_type, &domain, &repo_full_path, true);
                git::set_remote_url(&url, "origin", repo_path)
                    .map_err(|e| format!("failed to set remote URL: {e}"))?;
            }
            Method::Token => {
                let token = account.token.as_ref().ok_or_else(|| {
                    format!("account '{account_name}' has no token configuration")
                })?;
                git::ensure_credential_store(repo_path)
                    .map_err(|e| format!("failed to set up credential store: {e}"))?;
                let host =
                    git::host_without_port(&git::get_platform_ssh_host(&platform_type, &domain));
                git::write_credentials(&token.username, &token.token, &host)
                    .map_err(|e| format!("failed to write credentials: {e}"))?;
                git::unset_local_config("core.sshCommand", repo_path)
                    .map_err(|e| format!("failed to clear SSH key setting: {e}"))?;
                let url = git::build_remote_url(&platform_type, &domain, &repo_full_path, false);
                git::set_remote_url(&url, "origin", repo_path)
                    .map_err(|e| format!("failed to set remote URL: {e}"))?;
            }
        }
        // an account without its own identity must not inherit the previous one's
        if account.git_user_name.is_empty() {
            git::unset_local_config("user.name", repo_path)
                .map_err(|e| format!("failed to clear user.name: {e}"))?;
        }
        if account.git_email.is_empty() {
            git::unset_local_config("user.email", repo_path)
                .map_err(|e| format!("failed to clear user.email: {e}"))?;
        }
        git::set_local_identity(&account.git_user_name, &account.git_email, repo_path)
            .map_err(|e| format!("failed to set git identity: {e}"))?;
        self.log_activity(ActivityLogEntry {
            timestamp: now_rfc3339(),
            action: "switch".into(),
            account_name: account_name.to_string(),
            repo_path: repo_full_path,
            method: method.as_str().into(),
            platform: platform_type,
            success: true,
            error: String::new(),
        });
        Ok(())
    }

    pub fn log_activity(&mut self, mut entry: ActivityLogEntry) {
        if entry.timestamp.is_empty() {
            entry.timestamp = now_rfc3339();
        }
        self.cfg.activity_log.push(entry);
        let len = self.cfg.activity_log.len();
        if len > MAX_ACTIVITY_LOG_ENTRIES {
            self.cfg
                .activity_log
                .drain(..len - MAX_ACTIVITY_LOG_ENTRIES);
        }
    }

    /// Most recent entries first.
    pub fn recent_activity(&self, limit: usize) -> Vec<ActivityLogEntry> {
        let log = &self.cfg.activity_log;
        let limit = if limit == 0 || limit > log.len() {
            log.len()
        } else {
            limit
        };
        log[log.len() - limit..].iter().rev().cloned().collect()
    }

    /// Compares origin's host with the account's host (aliases excepted).
    pub fn host_mismatch(&self, account_name: &str, repo_path: &str) -> Option<(String, String)> {
        let acc = self.find(account_name)?;
        let remote_url = git::get_remote_url("origin", repo_path).ok()?;
        let info = git::parse_url(&remote_url).ok()?;
        if info.host.is_empty() {
            return None;
        }
        let remote_host = info.host.to_lowercase();
        let acct_host = account_host(acc);
        if remote_host == acct_host {
            return None;
        }
        if let Some(s) = &acc.ssh {
            if s.host_alias.eq_ignore_ascii_case(&remote_host) {
                return None;
            }
        }
        Some((remote_host, acct_host))
    }
}

/// Go's `strings.EqualFold` (simple Unicode case folding).
pub fn eq_fold(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PlatformConfig, SshConfig};

    fn acc(name: &str) -> Account {
        Account {
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn add_rejects_duplicates_and_normalizes_domains() {
        let mut cfg = AppConfig::default();
        let mut m = Manager::new(&mut cfg);
        m.add(acc(" work ")).unwrap();
        assert_eq!(
            m.add(acc("WORK")).unwrap_err(),
            "account with name 'WORK' already exists"
        );
        assert_eq!(m.add(acc("  ")).unwrap_err(), "account name is required");
        let mut gl = acc("corp");
        gl.platform = Some(PlatformConfig {
            kind: "gitlab".into(),
            domain: "https://GitLab.Corp.com/".into(),
            ..Default::default()
        });
        m.add(gl).unwrap();
        assert_eq!(m.find("corp").unwrap().domain(), "gitlab.corp.com");
        let mut bad = acc("bad");
        bad.platform = Some(PlatformConfig {
            kind: "other".into(),
            domain: "a_b".into(),
            ..Default::default()
        });
        assert!(m.add(bad).is_err());
        assert_eq!(m.cfg.accounts[0].name, "work");
        m.remove("Work").unwrap();
        assert_eq!(m.remove("nope").unwrap_err(), "account 'nope' not found");
    }

    #[test]
    fn activity_log_is_bounded_and_reversed() {
        let mut cfg = AppConfig::default();
        let mut m = Manager::new(&mut cfg);
        for i in 0..505 {
            m.log_activity(ActivityLogEntry {
                action: format!("a{i}"),
                ..Default::default()
            });
        }
        assert_eq!(m.cfg.activity_log.len(), MAX_ACTIVITY_LOG_ENTRIES);
        assert_eq!(m.cfg.activity_log[0].action, "a5");
        let recent = m.recent_activity(2);
        assert_eq!(recent[0].action, "a504");
        assert_eq!(recent[1].action, "a503");
        assert!(!recent[0].timestamp.is_empty());
    }

    #[test]
    fn switch_without_ssh_config_fails_before_touching_git() {
        let mut cfg = AppConfig {
            accounts: vec![acc("t")],
            ..Default::default()
        };
        cfg.accounts[0].ssh = None::<SshConfig>;
        let mut m = Manager::new(&mut cfg);
        assert_eq!(
            m.switch("missing", Method::Ssh, "/nonexistent")
                .unwrap_err(),
            "account 'missing' not found"
        );
    }
}
