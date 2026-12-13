//! Port of `internal/account/validator.go`: duplicate checks for new accounts.

use super::eq_fold;
use crate::config::Account;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationResult {
    pub is_valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct DuplicateValidator<'a> {
    accounts: &'a [Account],
}

fn platform_or_github(acc: &Account) -> String {
    acc.platform_type()
}

fn normalize_path(p: &str) -> String {
    p.to_lowercase().replace('\\', "/")
}

impl<'a> DuplicateValidator<'a> {
    pub fn new(accounts: &'a [Account]) -> Self {
        DuplicateValidator { accounts }
    }

    pub fn validate_new(&self, account: &Account) -> ValidationResult {
        let mut r = ValidationResult {
            is_valid: true,
            ..Default::default()
        };
        if self.check_name_duplicate(&account.name) {
            r.is_valid = false;
            r.errors
                .push(format!("Account name '{}' already exists", account.name));
        }
        let platform = platform_or_github(account);
        if !account.git_email.is_empty() {
            if let Some(c) = self.check_email_duplicate(&account.git_email, &platform) {
                r.warnings.push(format!(
                    "Email '{}' is already used by account '{}' on {platform}",
                    account.git_email, c.name
                ));
            }
        }
        if let Some(s) = &account.ssh {
            if !s.key_path.is_empty() {
                if let Some(c) = self.check_ssh_key_duplicate(&s.key_path) {
                    r.warnings.push(format!(
                        "SSH key '{}' is already used by account '{}'",
                        s.key_path, c.name
                    ));
                }
            }
        }
        if let Some(t) = &account.token {
            if !t.username.is_empty() {
                if let Some(c) = self.check_token_duplicate(&t.username, &platform) {
                    r.warnings.push(format!(
                        "Token username '{}' is already used by account '{}' on {platform}",
                        t.username, c.name
                    ));
                }
            }
        }
        r
    }

    pub fn check_name_duplicate(&self, name: &str) -> bool {
        self.accounts.iter().any(|a| eq_fold(&a.name, name))
    }

    pub fn check_email_duplicate(&self, email: &str, platform: &str) -> Option<&'a Account> {
        self.accounts
            .iter()
            .find(|a| eq_fold(&a.git_email, email) && eq_fold(&platform_or_github(a), platform))
    }

    pub fn check_ssh_key_duplicate(&self, key_path: &str) -> Option<&'a Account> {
        let n = normalize_path(key_path);
        self.accounts.iter().find(|a| {
            a.ssh
                .as_ref()
                .is_some_and(|s| !s.key_path.is_empty() && normalize_path(&s.key_path) == n)
        })
    }

    pub fn check_token_duplicate(&self, username: &str, platform: &str) -> Option<&'a Account> {
        self.accounts.iter().find(|a| {
            a.token
                .as_ref()
                .is_some_and(|t| eq_fold(&t.username, username))
                && eq_fold(&platform_or_github(a), platform)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SshConfig, TokenConfig};

    #[test]
    fn duplicates_are_reported() {
        let existing = vec![Account {
            name: "Work".into(),
            git_email: "me@corp.com".into(),
            ssh: Some(SshConfig {
                key_path: "~/.ssh/ID_work".into(),
                host_alias: String::new(),
            }),
            token: Some(TokenConfig {
                username: "me".into(),
                token: "t".into(),
            }),
            ..Default::default()
        }];
        let v = DuplicateValidator::new(&existing);
        let candidate = Account {
            name: "work".into(),
            git_email: "ME@corp.com".into(),
            ssh: Some(SshConfig {
                key_path: "~/.ssh/id_work".into(),
                host_alias: String::new(),
            }),
            token: Some(TokenConfig {
                username: "ME".into(),
                token: "x".into(),
            }),
            ..Default::default()
        };
        let r = v.validate_new(&candidate);
        assert!(!r.is_valid);
        assert_eq!(r.errors, vec!["Account name 'work' already exists"]);
        assert_eq!(r.warnings.len(), 3);
        assert!(v.check_email_duplicate("me@corp.com", "gitlab").is_none());
    }
}
