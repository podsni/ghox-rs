//! Port of `internal/git`: repository queries, local config, credentials and token checks.

pub mod clone;
pub mod remote;

pub use clone::*;
pub use remote::*;

use crate::config::write_atomic;
use crate::{gopath, platform, shell};

pub fn is_git_repo(path: &str) -> bool {
    shell::run_in_dir(path, "git", &["rev-parse", "--is-inside-work-tree"]).is_ok()
}

pub fn get_git_root(path: &str) -> Result<String, shell::CmdError> {
    shell::run_in_dir(path, "git", &["rev-parse", "--show-toplevel"])
}

fn or_dot(path: &str) -> &str {
    if path.is_empty() {
        "."
    } else {
        path
    }
}

pub fn get_remote_url(remote: &str, path: &str) -> Result<String, shell::CmdError> {
    let remote = if remote.is_empty() { "origin" } else { remote };
    shell::run_in_dir(or_dot(path), "git", &["remote", "get-url", remote])
}

pub fn set_remote_url(url: &str, remote: &str, path: &str) -> Result<(), shell::CmdError> {
    let remote = if remote.is_empty() { "origin" } else { remote };
    shell::run_in_dir(or_dot(path), "git", &["remote", "set-url", remote, url]).map(|_| ())
}

pub fn set_local_identity(name: &str, email: &str, path: &str) -> Result<(), String> {
    let path = or_dot(path);
    if !name.is_empty() {
        shell::run_in_dir(path, "git", &["config", "user.name", name])
            .map_err(|e| format!("failed to set user.name: {e}"))?;
    }
    if !email.is_empty() {
        shell::run_in_dir(path, "git", &["config", "user.email", email])
            .map_err(|e| format!("failed to set user.email: {e}"))?;
    }
    Ok(())
}

pub fn set_global_identity(name: &str, email: &str) -> Result<(), String> {
    if !name.is_empty() {
        shell::run("git", &["config", "--global", "user.name", name])
            .map_err(|e| format!("failed to set global user.name: {e}"))?;
    }
    if !email.is_empty() {
        shell::run("git", &["config", "--global", "user.email", email])
            .map_err(|e| format!("failed to set global user.email: {e}"))?;
    }
    Ok(())
}

/// The effective `user.name` and `user.email` ("" when unset).
pub fn get_current_user(path: &str) -> (String, String) {
    let path = or_dot(path);
    let name = shell::run_in_dir(path, "git", &["config", "user.name"]).unwrap_or_default();
    let email = shell::run_in_dir(path, "git", &["config", "user.email"]).unwrap_or_default();
    (name, email)
}

pub fn get_current_branch(path: &str) -> String {
    shell::run_in_dir(or_dot(path), "git", &["branch", "--show-current"]).unwrap_or_default()
}

pub fn get_local_config(key: &str, path: &str) -> String {
    shell::run_in_dir(path, "git", &["config", "--local", "--get", key])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn set_local_config(key: &str, value: &str, path: &str) -> Result<(), shell::CmdError> {
    shell::run_in_dir(path, "git", &["config", "--local", key, value]).map(|_| ())
}

/// Removes a repository-local setting; a missing key is not an error.
pub fn unset_local_config(key: &str, path: &str) -> Result<(), shell::CmdError> {
    if get_local_config(key, path).is_empty() {
        return Ok(());
    }
    shell::run_in_dir(path, "git", &["config", "--local", "--unset-all", key]).map(|_| ())
}

fn quote_for_git(p: &str) -> String {
    let mut out = String::new();
    for c in gopath::to_slash(p).chars() {
        match c {
            '\\' | '"' | '$' | '`' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// The `core.sshCommand` that pins one key for a repository.
pub fn ssh_command_for_key(key_path: &str) -> String {
    format!(
        "ssh -i \"{}\" -o IdentitiesOnly=yes",
        quote_for_git(key_path)
    )
}

/// The `credential.helper` value pointing at a credentials file.
pub fn credential_helper_value(cred_path: &str) -> String {
    format!("store --file \"{}\"", quote_for_git(cred_path))
}

/// The key given with `-i` in an ssh command line.
pub fn key_from_ssh_command(cmd: &str) -> String {
    let fields = split_shell_words(cmd);
    for (i, f) in fields.iter().enumerate() {
        if f == "-i" && i + 1 < fields.len() {
            return fields[i + 1].clone();
        }
        if f.starts_with("-i") && f.len() > 2 {
            return f[2..].to_string();
        }
    }
    String::new()
}

/// Splits like a POSIX shell, enough for commands ghox writes itself.
pub fn split_shell_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
            in_word = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                cur.push(c);
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            in_word = true;
        } else if c == ' ' || c == '\t' {
            if in_word {
                words.push(std::mem::take(&mut cur));
                in_word = false;
            }
        } else {
            cur.push(c);
            in_word = true;
        }
    }
    if in_word {
        words.push(cur);
    }
    words
}

// ---- ~/.git-credentials -------------------------------------------------------

/// The parts of a credential URL ghox looks at, parsed like Go's `url.Parse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredUrl {
    pub host: String,
    pub username: Option<String>,
}

fn unhex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes; `None` on a malformed escape (Go returns an error).
pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if i + 2 >= b.len() {
                return None;
            }
            let hi = unhex(*b.get(i + 1)?)?;
            let lo = unhex(*b.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Parses a stored credential line; `None` where Go's parser fails.
pub fn parse_cred_url(line: &str) -> Option<CredUrl> {
    let rest = match line.find("://") {
        Some(i) => {
            let scheme = &line[..i];
            if scheme.is_empty()
                || !scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            {
                return None;
            }
            &line[i + 3..]
        }
        None => {
            return Some(CredUrl {
                host: String::new(),
                username: None,
            })
        }
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            let user_part = userinfo.split(':').next().unwrap_or("");
            let username = percent_decode(user_part)?;
            if userinfo.contains(':') {
                percent_decode(&userinfo[userinfo.find(':').unwrap_or(0) + 1..])?;
            }
            Some(CredUrl {
                host: authority[at + 1..].to_string(),
                username: Some(username),
            })
        }
        None => Some(CredUrl {
            host: authority.to_string(),
            username: None,
        }),
    }
}

/// Go's `shouldEscape(c, encodeUserPassword)`.
fn escape_userinfo(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'~' | b'$' | b'&' | b'+' | b',' | b';' | b'='
            );
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The stored line for a token (`https://user:token@host`).
pub fn credential_line(username: &str, token: &str, host: &str) -> String {
    format!(
        "https://{}:{}@{host}",
        escape_userinfo(username),
        escape_userinfo(token)
    )
}

fn credential_host(line: &str) -> String {
    parse_cred_url(line).map(|u| u.host).unwrap_or_default()
}

/// Replaces every credential for `host` with one for `username`/`token`.
pub fn update_credential_lines(existing: &str, username: &str, token: &str, host: &str) -> String {
    let mut kept: Vec<String> = existing
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty() && !credential_host(l).eq_ignore_ascii_case(host))
        .map(String::from)
        .collect();
    kept.push(credential_line(username, token, host));
    kept.join("\n") + "\n"
}

/// The username stored for `host` in ~/.git-credentials.
pub fn credential_username(host: &str) -> String {
    let Ok(data) = std::fs::read_to_string(platform::git_credentials_path()) else {
        return String::new();
    };
    for line in data.split('\n') {
        if let Some(u) = parse_cred_url(line.trim()) {
            if let Some(name) = u.username {
                if u.host.eq_ignore_ascii_case(host) {
                    return name;
                }
            }
        }
    }
    String::new()
}

/// Removes the stored token of `username` on exactly `host`.
pub fn remove_credential(username: &str, host: &str) -> Result<bool, String> {
    let cred_path = platform::git_credentials_path();
    let data = match std::fs::read(&cred_path) {
        Ok(d) => String::from_utf8_lossy(&d).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(crate::config::go_io_error("open", &cred_path, &e)),
    };
    let mut kept = Vec::new();
    let mut removed = false;
    for line in data.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(u) = parse_cred_url(trimmed) {
            if u.username.as_deref() == Some(username) && u.host.eq_ignore_ascii_case(host) {
                removed = true;
                continue;
            }
        }
        kept.push(trimmed.to_string());
    }
    if !removed {
        return Ok(false);
    }
    let mut content = kept.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    let prefix = format!(".{}-", gopath::base(&cred_path));
    write_atomic(&cred_path, content.as_bytes(), 0o600, &prefix)?;
    Ok(true)
}

/// Points this repository's credential helper at ~/.git-credentials.
pub fn ensure_credential_store(path: &str) -> Result<(), shell::CmdError> {
    let value = credential_helper_value(&platform::git_credentials_path());
    shell::run_in_dir(
        or_dot(path),
        "git",
        &["config", "credential.helper", &value],
    )
    .map(|_| ())
}

/// Stores the token for `host` (mode 0600), replacing older entries for that host.
pub fn write_credentials(username: &str, token: &str, host: &str) -> Result<(), String> {
    let host = if host.is_empty() { "github.com" } else { host };
    let cred_path = platform::git_credentials_path();
    let existing = match std::fs::read(&cred_path) {
        Ok(d) => String::from_utf8_lossy(&d).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(format!(
                "failed to read {cred_path}: {}",
                crate::config::go_io_error("open", &cred_path, &e)
            ))
        }
    };
    let content = update_credential_lines(&existing, username, token, host);
    write_atomic(&cred_path, content.as_bytes(), 0o600, ".git-credentials-")
}

/// The REST API root used to check a token.
pub fn token_api_base(platform_type: &str, domain: &str, api_url: &str) -> String {
    if !api_url.is_empty() {
        return api_url.trim_end_matches('/').to_string();
    }
    let mut domain = host_without_port(&normalize_host(domain));
    match platform_type.to_lowercase().as_str() {
        "gitlab" => {
            if domain.is_empty() {
                domain = "gitlab.com".into();
            }
            format!("https://{domain}/api/v4")
        }
        "bitbucket" => "https://api.bitbucket.org/2.0".into(),
        "codeberg" => {
            if domain.is_empty() {
                domain = "codeberg.org".into();
            }
            format!("https://{domain}/api/v1")
        }
        "gitea" | "other" => {
            if domain.is_empty() {
                domain = "gitea.com".into();
            }
            format!("https://{domain}/api/v1")
        }
        _ => {
            if domain.is_empty() || domain == "github.com" {
                "https://api.github.com".into()
            } else {
                format!("https://{domain}/api/v3")
            }
        }
    }
}

/// Calls `<api>/user` with the token; returns (ok, message).
pub fn test_token_auth_for_platform(
    platform_type: &str,
    domain: &str,
    api_url: &str,
    username: &str,
    token: &str,
) -> (bool, String) {
    let endpoint = format!("{}/user", token_api_base(platform_type, domain, api_url));
    test_token_auth(&endpoint, platform_type, username, token)
}

pub fn test_token_auth(
    endpoint: &str,
    platform_type: &str,
    username: &str,
    token: &str,
) -> (bool, String) {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(15))
        .build();
    let mut req = agent.get(endpoint).set("User-Agent", "ghox");
    if platform_type.eq_ignore_ascii_case("gitlab") {
        req = req.set("PRIVATE-TOKEN", token);
    } else {
        let basic = base64_encode(format!("{username}:{token}").as_bytes());
        req = req.set("Authorization", &format!("Basic {basic}"));
    }
    match req.call() {
        Ok(resp) if resp.status() == 200 => (true, "HTTP 200 OK".into()),
        Ok(resp) => (false, format!("HTTP {}", resp.status())),
        Err(ureq::Error::Status(code, _)) => (false, format!("HTTP {code}")),
        Err(_) => (false, "network error".into()),
    }
}

/// Standard base64 (for HTTP Basic auth).
pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn get_config_list() -> Result<String, shell::CmdError> {
    shell::run("git", &["config", "--list"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_command_round_trips() {
        let cmd = ssh_command_for_key("/home/u/my keys/id\"x$");
        assert_eq!(
            cmd,
            "ssh -i \"/home/u/my keys/id\\\"x\\$\" -o IdentitiesOnly=yes"
        );
        assert_eq!(key_from_ssh_command(&cmd), "/home/u/my keys/id\"x$");
        assert_eq!(key_from_ssh_command("ssh -i/k/a -o X"), "/k/a");
        assert_eq!(key_from_ssh_command("ssh -o X"), "");
        assert_eq!(
            split_shell_words("a 'b c' \"d\\\"e\""),
            vec!["a", "b c", "d\"e"]
        );
    }

    #[test]
    fn credential_lines_match_go() {
        assert_eq!(
            credential_line("me", "t@k:/n", "github.com"),
            "https://me:t%40k%3A%2Fn@github.com"
        );
        let out = update_credential_lines(
            "https://a:1@github.com\nhttps://b:2@gitlab.com\n\nhttps://c:3@GitHub.com\n",
            "me",
            "tok",
            "github.com",
        );
        assert_eq!(out, "https://b:2@gitlab.com\nhttps://me:tok@github.com\n");
        assert_eq!(
            parse_cred_url("https://u%40x:p@host.example:8443/path"),
            Some(CredUrl {
                host: "host.example:8443".into(),
                username: Some("u@x".into())
            })
        );
        assert_eq!(parse_cred_url("https://u%zz:p@h"), None);
        assert_eq!(base64_encode(b"me:tok"), "bWU6dG9r");
        assert_eq!(base64_encode(b"a"), "YQ==");
    }

    #[test]
    fn token_api_bases() {
        assert_eq!(token_api_base("github", "", ""), "https://api.github.com");
        assert_eq!(
            token_api_base("github", "ghe.corp:8443", ""),
            "https://ghe.corp/api/v3"
        );
        assert_eq!(
            token_api_base("gitlab", "", ""),
            "https://gitlab.com/api/v4"
        );
        assert_eq!(token_api_base("gitea", "", ""), "https://gitea.com/api/v1");
        assert_eq!(token_api_base("x", "", "http://h/api/"), "http://h/api");
    }
}
