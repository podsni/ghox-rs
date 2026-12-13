//! Port of `internal/git/remote.go`: parse, normalize and build remote URLs.

use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UrlInfo {
    pub url: String,
    pub is_ssh: bool,
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub platform: String,
}

fn scp_like() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[^@/\s:]+@([^:/\s]+):(.+)$").expect("regex"))
}
fn ssh_scheme() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^ssh://(?:[^@/]+@)?([^/]+)/(.+)$").expect("regex"))
}
fn http_scheme() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^https?://(?:[^@/]+@)?([^/]+)/(.+)$").expect("regex"))
}

fn split_repo_url(raw: &str) -> Result<(String, String), String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("empty URL".into());
    }
    let mut found = None;
    for (i, re) in [scp_like(), ssh_scheme(), http_scheme()].iter().enumerate() {
        if let Some(c) = re.captures(raw) {
            found = Some((c[1].to_string(), c[2].to_string(), i == 2));
            break;
        }
    }
    let Some((host, mut repo_path, is_http)) = found else {
        return Err(format!("unable to parse URL: {raw}"));
    };
    if is_http {
        if let Some(idx) = repo_path.find(['?', '#']) {
            repo_path.truncate(idx);
        }
    }
    let mut p = repo_path.trim_matches('/');
    p = p.strip_suffix(".git").unwrap_or(p);
    let p = p.trim_matches('/').to_string();
    let segments: Vec<&str> = p.split('/').collect();
    if segments.len() < 2 || segments.iter().any(|s| s.is_empty()) {
        return Err(format!("unable to parse URL: {raw}"));
    }
    Ok((host, p))
}

/// Owner (first path segment) and repository (last segment).
pub fn parse_repo_from_url(raw: &str) -> Result<(String, String), String> {
    let (_, path) = split_repo_url(raw)?;
    let parts: Vec<&str> = path.split('/').collect();
    Ok((parts[0].to_string(), parts[parts.len() - 1].to_string()))
}

/// The full repository path (`group/subgroup/repo`) without `.git`.
pub fn repo_path_from_url(raw: &str) -> Result<String, String> {
    split_repo_url(raw).map(|(_, p)| p)
}

/// Adds `.git` and reports whether the URL is SSH.
pub fn normalize_url(raw: &str) -> Result<(String, bool), String> {
    if raw.trim().is_empty() {
        return Err("empty URL".into());
    }
    let mut url = raw.trim();
    url = url.strip_suffix('#').unwrap_or(url);
    let mut url = url.trim_end_matches('/').to_string();
    if scp_like().is_match(&url) || url.starts_with("ssh://") {
        if !url.ends_with(".git") {
            url.push_str(".git");
        }
        return Ok((url, true));
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        if !url.ends_with(".git") {
            url.push_str(".git");
        }
        return Ok((url, false));
    }
    Err(format!("invalid git URL format: {url}"))
}

pub fn parse_url(raw: &str) -> Result<UrlInfo, String> {
    let (normalized, is_ssh) = normalize_url(raw)?;
    let (owner, repo) = parse_repo_from_url(&normalized)?;
    let host = detect_host(&normalized);
    let platform = detect_platform(&host);
    Ok(UrlInfo {
        url: normalized,
        is_ssh,
        host,
        owner,
        repo,
        platform,
    })
}

fn detect_host(raw: &str) -> String {
    match split_repo_url(raw) {
        Ok((host, _)) => match host.rfind(':') {
            Some(idx) if !host[idx..].contains(']') => host[..idx].to_string(),
            _ => host,
        },
        Err(_) => String::new(),
    }
}

pub fn detect_platform(host: &str) -> String {
    let h = host.to_lowercase();
    for p in ["github", "gitlab", "bitbucket", "codeberg", "gitea"] {
        if h.contains(p) {
            return p.into();
        }
    }
    "other".into()
}

/// The default host of a platform ("" for self-hosted ones).
pub fn default_host(platform: &str) -> &'static str {
    match platform.to_lowercase().as_str() {
        "github" => "github.com",
        "gitlab" => "gitlab.com",
        "bitbucket" => "bitbucket.org",
        "codeberg" => "codeberg.org",
        _ => "",
    }
}

/// Reduces user input (URLs, `git@host`, trailing dots) to a lowercase host[:port].
pub fn normalize_host(input: &str) -> String {
    let mut h = input.trim();
    if let Some(i) = h.find("://") {
        h = &h[i + 3..];
    }
    if let Some(i) = h.find(['/', '?', '#']) {
        h = &h[..i];
    }
    if let Some(i) = h.rfind('@') {
        h = &h[i + 1..];
    }
    let lower = h.to_lowercase();
    let lower = lower.strip_suffix('.').unwrap_or(&lower);
    lower.strip_suffix(':').unwrap_or(lower).to_string()
}

pub fn host_without_port(host: &str) -> String {
    match host.rfind(':') {
        Some(i) if !host[i..].contains(']') => host[..i].to_string(),
        _ => host.to_string(),
    }
}

/// Go's `%q` for a rune.
fn quote_rune(c: char) -> String {
    match c {
        '\'' => "'\\''".into(),
        '\\' => "'\\\\'".into(),
        '\n' => "'\\n'".into(),
        '\t' => "'\\t'".into(),
        '\r' => "'\\r'".into(),
        c if c.is_control() => format!("'\\x{:02x}'", c as u32),
        c => format!("'{c}'"),
    }
}

/// Accepts `host` or `host:port` with lowercase letters, digits, dots and dashes.
pub fn validate_host(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err("domain is empty".into());
    }
    let (name, port) = match host.rfind(':') {
        Some(i) => (&host[..i], Some(&host[i + 1..])),
        None => (host, None),
    };
    if let Some(port) = port {
        if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("invalid port in {}", crate::gojson::go_quote(host)));
        }
    }
    if name.is_empty() || name.starts_with('.') || name.starts_with('-') {
        return Err(format!("invalid domain {}", crate::gojson::go_quote(host)));
    }
    for c in name.chars() {
        if !(c == '.' || c == '-' || c.is_ascii_lowercase() || c.is_ascii_digit()) {
            return Err(format!(
                "invalid character {} in domain {}",
                quote_rune(c),
                crate::gojson::go_quote(host)
            ));
        }
    }
    Ok(())
}

/// Builds the SSH or HTTPS remote for a repository path on a platform/domain.
pub fn build_remote_url(platform: &str, domain: &str, repo_path: &str, use_ssh: bool) -> String {
    let mut domain = normalize_host(domain);
    if domain.is_empty() {
        domain = default_host(platform).to_string();
        if domain.is_empty() {
            domain = "github.com".into();
        }
    }
    let mut repo = repo_path.to_string();
    if !repo.ends_with(".git") {
        repo.push_str(".git");
    }
    if use_ssh {
        if domain.contains(':') {
            return format!("ssh://git@{domain}/{repo}");
        }
        return format!("git@{domain}:{repo}");
    }
    format!("https://{}/{repo}", host_without_port(&domain))
}

pub fn with_git_suffix(repo_path: &str) -> String {
    if repo_path.ends_with(".git") {
        repo_path.to_string()
    } else {
        format!("{repo_path}.git")
    }
}

/// The SSH host (possibly with a port) an account talks to.
pub fn get_platform_ssh_host(platform: &str, domain: &str) -> String {
    let d = normalize_host(domain);
    if !d.is_empty() {
        return d;
    }
    let h = default_host(platform);
    if h.is_empty() {
        "github.com".into()
    } else {
        h.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_remotes() {
        let i = parse_url("git@github.com:owner/repo.git").unwrap();
        assert_eq!(
            (i.host.as_str(), i.owner.as_str(), i.repo.as_str(), i.is_ssh),
            ("github.com", "owner", "repo", true)
        );
        let i = parse_url("https://gitlab.com/group/sub/proj").unwrap();
        assert_eq!(
            (i.owner.as_str(), i.repo.as_str(), i.platform.as_str()),
            ("group", "proj", "gitlab")
        );
        assert_eq!(
            repo_path_from_url("https://gitlab.com/group/sub/proj.git?x#y").unwrap(),
            "group/sub/proj"
        );
        let i = parse_url("ssh://git@git.corp:2222/team/app.git").unwrap();
        assert_eq!(
            (i.host.as_str(), i.platform.as_str()),
            ("git.corp", "other")
        );
        assert!(parse_url("https://github.com/onlyowner").is_err());
        assert!(parse_url("ftp://x/y/z").is_err());
        assert_eq!(
            normalize_url("https://github.com/o/r/").unwrap(),
            ("https://github.com/o/r.git".to_string(), false)
        );
    }

    #[test]
    fn hosts_and_building() {
        assert_eq!(
            normalize_host(" HTTPS://User@Git.Corp:2222/x?y "),
            "git.corp:2222"
        );
        assert_eq!(normalize_host("gitlab.example.com."), "gitlab.example.com");
        assert_eq!(host_without_port("git.corp:2222"), "git.corp");
        assert!(validate_host("git.corp:22").is_ok());
        assert_eq!(
            validate_host("git.corp:").unwrap_err(),
            "invalid port in \"git.corp:\""
        );
        assert_eq!(
            validate_host("-x.com").unwrap_err(),
            "invalid domain \"-x.com\""
        );
        assert_eq!(
            validate_host("a_b.com").unwrap_err(),
            "invalid character '_' in domain \"a_b.com\""
        );
        assert_eq!(
            build_remote_url("gitlab", "", "g/s/p", true),
            "git@gitlab.com:g/s/p.git"
        );
        assert_eq!(
            build_remote_url("other", "git.corp:2222", "t/a", true),
            "ssh://git@git.corp:2222/t/a.git"
        );
        assert_eq!(
            build_remote_url("other", "git.corp:2222", "t/a", false),
            "https://git.corp/t/a.git"
        );
        assert_eq!(
            build_remote_url("gitea", "", "t/a", false),
            "https://github.com/t/a.git"
        );
        assert_eq!(get_platform_ssh_host("bitbucket", ""), "bitbucket.org");
    }
}
