//! Port of `internal/account/health.go`: health indicators shown by `ghox list`.

use crate::config::{Account, HealthStatus, TokenConfig};
use crate::platform;
use chrono::{DateTime, Utc};

pub const HEALTH_VALID: &str = "✓";
pub const HEALTH_INVALID: &str = "✗";
pub const HEALTH_UNKNOWN: &str = "?";
/// Results older than this are shown as stale.
pub const STALE_THRESHOLD_SECS: i64 = 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HealthIndicators {
    pub ssh_key_exists: bool,
    pub ssh_key_valid: Option<bool>,
    pub token_valid: Option<bool>,
    pub last_checked: Option<DateTime<Utc>>,
    pub is_stale: bool,
}

pub fn indicator_from_bool(v: Option<bool>) -> &'static str {
    match v {
        None => HEALTH_UNKNOWN,
        Some(true) => HEALTH_VALID,
        Some(false) => HEALTH_INVALID,
    }
}

/// Valid when the key file exists and is a regular file.
pub fn check_ssh_key_health(key_path: &str) -> HealthIndicators {
    let mut h = HealthIndicators {
        last_checked: Some(Utc::now()),
        ..Default::default()
    };
    match std::fs::metadata(platform::expand_path(key_path)) {
        Err(_) => h.ssh_key_valid = Some(false),
        Ok(meta) => {
            h.ssh_key_exists = true;
            h.ssh_key_valid = Some(!meta.is_dir());
        }
    }
    h
}

pub fn check_token_health(token: Option<&TokenConfig>) -> HealthIndicators {
    let mut h = HealthIndicators {
        last_checked: Some(Utc::now()),
        ..Default::default()
    };
    if token.is_none_or(|t| t.token.is_empty()) {
        h.token_valid = Some(false);
    }
    h
}

pub fn is_stale_check(last: Option<DateTime<Utc>>) -> bool {
    match last {
        None => true,
        Some(t) => (Utc::now() - t).num_seconds() > STALE_THRESHOLD_SECS,
    }
}

/// Parses Go's `time.RFC3339` timestamps.
pub fn parse_rfc3339(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Combines the key on disk with the last `ghox health` result.
pub fn get_account_health(acc: &Account, status: Option<&HealthStatus>) -> HealthIndicators {
    let mut h = HealthIndicators {
        is_stale: true,
        ..Default::default()
    };
    if let Some(s) = &acc.ssh {
        if !s.key_path.is_empty() {
            let k = check_ssh_key_health(&s.key_path);
            h.ssh_key_exists = k.ssh_key_exists;
            h.ssh_key_valid = k.ssh_key_valid;
        }
    }
    if let Some(st) = status {
        h.token_valid = st.token_valid;
        if let Some(v) = st.ssh_valid {
            if acc.ssh.is_some() && h.ssh_key_valid.is_none_or(|x| x) {
                h.ssh_key_valid = Some(v);
            }
        }
        if !st.last_checked.is_empty() {
            if let Some(t) = parse_rfc3339(&st.last_checked) {
                h.last_checked = Some(t);
                h.is_stale = is_stale_check(Some(t));
            }
        }
    }
    h
}

pub fn format_health_display(h: &HealthIndicators) -> String {
    let mut r = String::new();
    if h.ssh_key_valid.is_some() {
        r.push_str("SSH:");
        r.push_str(indicator_from_bool(h.ssh_key_valid));
    }
    if h.token_valid.is_some() {
        if !r.is_empty() {
            r.push(' ');
        }
        r.push_str("Token:");
        r.push_str(indicator_from_bool(h.token_valid));
    } else if r.is_empty() {
        r = HEALTH_UNKNOWN.into();
    }
    if h.is_stale && h.last_checked.is_some() {
        r.push_str(" (stale)");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SshConfig;

    #[test]
    fn health_display() {
        let acc = Account {
            name: "a".into(),
            ssh: Some(SshConfig {
                key_path: "/nonexistent/key".into(),
                host_alias: String::new(),
            }),
            ..Default::default()
        };
        assert_eq!(
            format_health_display(&get_account_health(&acc, None)),
            "SSH:✗"
        );
        let st = HealthStatus {
            account_name: "a".into(),
            ssh_valid: Some(true),
            token_valid: Some(false),
            last_checked: "2020-01-01T00:00:00Z".into(),
            ..Default::default()
        };
        // a missing key stays invalid even if an old check passed
        assert_eq!(
            format_health_display(&get_account_health(&acc, Some(&st))),
            "SSH:✗ Token:✗ (stale)"
        );
        let none = Account {
            name: "n".into(),
            ..Default::default()
        };
        assert_eq!(format_health_display(&get_account_health(&none, None)), "?");
        let fresh = HealthStatus {
            last_checked: super::super::now_rfc3339(),
            token_valid: Some(true),
            ..Default::default()
        };
        assert_eq!(
            format_health_display(&get_account_health(&none, Some(&fresh))),
            "Token:✓"
        );
        assert_eq!(check_token_health(None).token_valid, Some(false));
    }
}
