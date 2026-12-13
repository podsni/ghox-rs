//! Port of `internal/account/detect.go`: which account a repository currently uses.

use super::{eq_fold, Manager, PLATFORM_GITHUB};
use crate::config::Account;
use crate::{git, platform};

pub const SCORE_USER_EMAIL: u32 = 35;
pub const SCORE_USER_NAME: u32 = 20;
pub const SCORE_CREDENTIAL: u32 = 35;
pub const SCORE_PLATFORM: u32 = 10;
/// Identity or credential evidence is needed: platform alone never qualifies.
pub const MIN_CONFIDENCE_SCORE: u32 = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchScore {
    pub account_name: String,
    pub score: u32,
    pub matched_fields: Vec<String>,
    pub is_active: bool,
    /// Another account reached the same score.
    pub ambiguous: bool,
}

/// What detection looks at in a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoContext {
    pub user_name: String,
    pub user_email: String,
    pub host: String,
    pub is_ssh: bool,
    pub ssh_key: String,
    pub credential_user: String,
}

pub fn load_repo_context(repo_path: &str) -> Option<RepoContext> {
    if !git::is_git_repo(repo_path) {
        return None;
    }
    let (user_name, user_email) = git::get_current_user(repo_path);
    let remote_url = git::get_remote_url("origin", repo_path).unwrap_or_default();
    if user_name.is_empty() && user_email.is_empty() && remote_url.is_empty() {
        return None;
    }
    let mut ctx = RepoContext {
        user_name,
        user_email,
        is_ssh: remote_url.starts_with("git@") || remote_url.starts_with("ssh://"),
        ..Default::default()
    };
    if let Ok(info) = git::parse_url(&remote_url) {
        ctx.host = info.host.to_lowercase();
    }
    if ctx.is_ssh {
        let key = git::key_from_ssh_command(&git::get_local_config("core.sshCommand", repo_path));
        if !key.is_empty() {
            ctx.ssh_key = platform::normalize_path(&key);
        }
    } else if !ctx.host.is_empty() {
        ctx.credential_user = git::credential_username(&ctx.host);
    }
    Some(ctx)
}

/// The host an account talks to, without port.
pub fn account_host(acc: &Account) -> String {
    let (mut kind, mut domain) = (PLATFORM_GITHUB.to_string(), String::new());
    if let Some(p) = &acc.platform {
        if !p.kind.is_empty() {
            kind = p.kind.clone();
        }
        domain = p.domain.clone();
    }
    let host = git::get_platform_ssh_host(&kind, &domain).to_lowercase();
    match host.rfind(':') {
        Some(i) => host[..i].to_string(),
        None => host,
    }
}

pub fn score_account(acc: &Account, ctx: &RepoContext) -> MatchScore {
    let mut s = MatchScore {
        account_name: acc.name.clone(),
        ..Default::default()
    };
    let mut add = |points: u32, field: &str| {
        s.score += points;
        s.matched_fields.push(field.to_string());
    };
    if !acc.git_email.is_empty() && eq_fold(&acc.git_email, &ctx.user_email) {
        add(SCORE_USER_EMAIL, "user.email");
    }
    if !acc.git_user_name.is_empty() && eq_fold(&acc.git_user_name, &ctx.user_name) {
        add(SCORE_USER_NAME, "user.name");
    }
    let ssh_match = ctx.is_ssh
        && !ctx.ssh_key.is_empty()
        && acc
            .ssh
            .as_ref()
            .is_some_and(|k| platform::normalize_path(&k.key_path) == ctx.ssh_key);
    let token_match = !ctx.is_ssh
        && !ctx.credential_user.is_empty()
        && acc
            .token
            .as_ref()
            .is_some_and(|t| eq_fold(&t.username, &ctx.credential_user));
    if ssh_match {
        add(SCORE_CREDENTIAL, "ssh key");
    } else if token_match {
        add(SCORE_CREDENTIAL, "token");
    }
    if !ctx.host.is_empty() && account_host(acc) == ctx.host {
        add(SCORE_PLATFORM, "platform");
    }
    s
}

/// Picks the best account above the threshold, flagging ties.
pub fn best_match(accounts: &[Account], ctx: &RepoContext) -> Option<MatchScore> {
    let mut best: Option<MatchScore> = None;
    for acc in accounts {
        let s = score_account(acc, ctx);
        if s.score < MIN_CONFIDENCE_SCORE {
            continue;
        }
        match &mut best {
            Some(b) if s.score == b.score => b.ambiguous = true,
            Some(b) if s.score < b.score => {}
            _ => {
                best = Some(MatchScore {
                    is_active: true,
                    ..s
                })
            }
        }
    }
    best
}

impl Manager<'_> {
    pub fn detect_active_with_score(&self, repo_path: &str) -> Option<MatchScore> {
        let repo_path = if repo_path.is_empty() { "." } else { repo_path };
        let ctx = load_repo_context(repo_path)?;
        best_match(&self.cfg.accounts, &ctx)
    }

    /// The active account, or "" when none (or several equally) match.
    pub fn detect_active(&self, repo_path: &str) -> String {
        match self.detect_active_with_score(repo_path) {
            Some(b) if !b.ambiguous => b.account_name,
            _ => String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteInfo {
    pub remote_url: String,
    pub repo_path: String,
    pub auth_type: String,
    pub platform: String,
    pub owner: String,
    pub repo: String,
}

pub fn get_remote_info(repo_path: &str) -> Option<RemoteInfo> {
    let repo_path = if repo_path.is_empty() { "." } else { repo_path };
    let remote_url = git::get_remote_url("origin", repo_path).ok()?;
    let (owner, repo) = git::parse_repo_from_url(&remote_url).ok()?;
    let is_ssh = remote_url.starts_with("git@") || remote_url.starts_with("ssh://");
    let platform = git::parse_url(&remote_url)
        .map(|i| i.platform)
        .unwrap_or_else(|_| "github".into());
    Some(RemoteInfo {
        repo_path: format!("{owner}/{repo}"),
        auth_type: if is_ssh { "ssh" } else { "https" }.into(),
        platform,
        owner,
        repo,
        remote_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PlatformConfig, SshConfig, TokenConfig};

    fn ctx() -> RepoContext {
        RepoContext {
            user_name: "Jane".into(),
            user_email: "jane@corp.com".into(),
            host: "github.com".into(),
            is_ssh: true,
            // normalized like load_repo_context does (backslashes on Windows)
            ssh_key: crate::platform::normalize_path("/home/j/.ssh/id_work"),
            credential_user: String::new(),
        }
    }

    #[test]
    fn identity_and_key_score() {
        let acc = Account {
            name: "work".into(),
            git_user_name: "jane".into(),
            git_email: "JANE@corp.com".into(),
            ssh: Some(SshConfig {
                key_path: "/home/j/.ssh/id_work".into(),
                host_alias: String::new(),
            }),
            ..Default::default()
        };
        let s = score_account(&acc, &ctx());
        assert_eq!(s.score, 100);
        assert_eq!(
            s.matched_fields,
            vec!["user.email", "user.name", "ssh key", "platform"]
        );
    }

    #[test]
    fn platform_alone_is_not_enough_and_ties_are_ambiguous() {
        let plain = Account {
            name: "a".into(),
            ..Default::default()
        };
        assert!(best_match(std::slice::from_ref(&plain), &ctx()).is_none());
        let a = Account {
            name: "a".into(),
            git_email: "jane@corp.com".into(),
            ..Default::default()
        };
        let b = Account {
            name: "b".into(),
            git_email: "jane@corp.com".into(),
            ..Default::default()
        };
        let best = best_match(&[a.clone(), b], &ctx()).unwrap();
        assert_eq!(best.account_name, "a");
        assert!(best.ambiguous);
        let gitlab = Account {
            platform: Some(PlatformConfig {
                kind: "gitlab".into(),
                ..Default::default()
            }),
            ..a.clone()
        };
        let best = best_match(&[gitlab, a], &ctx()).unwrap();
        assert_eq!((best.score, best.ambiguous), (45, false));
    }

    #[test]
    fn token_credential_counts_over_https() {
        let c = RepoContext {
            is_ssh: false,
            ssh_key: String::new(),
            credential_user: "Me".into(),
            ..ctx()
        };
        let acc = Account {
            name: "t".into(),
            token: Some(TokenConfig {
                username: "me".into(),
                token: "x".into(),
            }),
            ..Default::default()
        };
        assert_eq!(
            score_account(&acc, &c).matched_fields,
            vec!["token", "platform"]
        );
        assert_eq!(
            account_host(&Account {
                platform: Some(PlatformConfig {
                    kind: "other".into(),
                    domain: "Git.Corp:2222".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            "git.corp"
        );
    }
}
