//! Port of `internal/ssh`: key generation/import, permissions and connection tests.

pub mod config;
pub use config::*;

use crate::{gopath, platform, shell};
use regex::Regex;
use std::sync::OnceLock;

/// Creates an ed25519 key without passphrase (refuses to overwrite).
pub fn generate_key(key_path: &str, comment: &str) -> Result<(), String> {
    let key_path = platform::expand_path(key_path);
    let dir = gopath::dir(&key_path);
    platform::ensure_dir(&dir, 0o700).map_err(|e| {
        format!(
            "failed to create directory: {}",
            crate::config::go_io_error("mkdir", &dir, &e)
        )
    })?;
    if platform::file_exists(&key_path) {
        return Err(format!("SSH key already exists: {key_path}"));
    }
    shell::run(
        "ssh-keygen",
        &["-t", "ed25519", "-f", &key_path, "-C", comment, "-N", ""],
    )
    .map_err(|e| format!("failed to generate SSH key: {e}"))?;
    set_key_permissions(&key_path).map_err(|e| format!("failed to set key permissions: {e}"))
}

fn same_file(a: &str, b: &str) -> bool {
    if gopath::clean(a) == gopath::clean(b) {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Copies a private key into place with mode 0600.
pub fn import_key(src: &str, dest: &str) -> Result<(), String> {
    let src = platform::expand_path(src);
    let dest = platform::expand_path(dest);
    if !platform::file_exists(&src) {
        return Err(format!("source key not found: {src}"));
    }
    let dir = gopath::dir(&dest);
    platform::ensure_dir(&dir, 0o700).map_err(|e| format!("failed to create directory: {e}"))?;
    if same_file(&src, &dest) {
        return Err(format!("source and destination are the same file: {src}"));
    }
    let data = std::fs::read(&src).map_err(|e| {
        format!(
            "failed to open source key: {}",
            crate::config::go_io_error("open", &src, &e)
        )
    })?;
    write_private(&dest, &data).map_err(|e| {
        format!(
            "failed to create destination key: {}",
            crate::config::go_io_error("open", &dest, &e)
        )
    })?;
    set_key_permissions(&dest)
}

#[cfg(unix)]
fn write_private(path: &str, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)
}

#[cfg(not(unix))]
fn write_private(path: &str, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}

/// Returns the `.pub` path, deriving it with `ssh-keygen -y` when missing.
pub fn ensure_public_key(private_key_path: &str) -> Result<String, String> {
    let private_key_path = platform::expand_path(private_key_path);
    let pub_path = format!("{private_key_path}.pub");
    if platform::file_exists(&pub_path) {
        return Ok(pub_path);
    }
    let out = shell::run("ssh-keygen", &["-y", "-f", &private_key_path])
        .map_err(|e| format!("failed to generate public key: {e}"))?;
    std::fs::write(&pub_path, format!("{}\n", out.trim()))
        .map_err(|e| format!("failed to write public key: {e}"))?;
    let _ = platform::chmod(&pub_path, 0o644);
    Ok(pub_path)
}

/// 0600 on the private key, 0644 on its `.pub`; a restrictive ACL on Windows.
pub fn set_key_permissions(key_path: &str) -> Result<(), String> {
    let key_path = platform::expand_path(key_path);
    if let Err(e) = platform::chmod(&key_path, 0o600) {
        if !platform::is_windows() {
            return Err(format!(
                "failed to set private key permissions: {}",
                crate::config::go_io_error("chmod", &key_path, &e)
            ));
        }
    }
    if platform::is_windows() {
        let _ = restrict_windows_key_acl(&key_path);
    }
    let pub_path = format!("{key_path}.pub");
    if platform::file_exists(&pub_path) {
        if let Err(e) = platform::chmod(&pub_path, 0o644) {
            if !platform::is_windows() {
                return Err(format!(
                    "failed to set public key permissions: {}",
                    crate::config::go_io_error("chmod", &pub_path, &e)
                ));
            }
        }
    }
    Ok(())
}

/// Fixes a key whose mode is not 0600/0400; returns whether it changed.
pub fn ensure_key_permissions(key_path: &str) -> Result<bool, String> {
    let key_path = platform::expand_path(key_path);
    let meta = std::fs::metadata(&key_path).map_err(|e| format!("cannot access key: {e}"))?;
    if platform::is_windows() {
        return restrict_windows_key_acl(&key_path).map(|_| false);
    }
    let mode = platform::mode_of(&meta);
    if mode != 0o600 && mode != 0o400 {
        platform::chmod(&key_path, 0o600).map_err(|e| format!("failed to fix permissions: {e}"))?;
        return Ok(true);
    }
    Ok(false)
}

/// Sets 0600 on every private key in ~/.ssh readable by others; returns the count.
pub fn fix_all_key_permissions() -> usize {
    if platform::is_windows() {
        return 0;
    }
    let mut fixed = 0;
    for key in list_private_keys().unwrap_or_default() {
        let Ok(meta) = std::fs::metadata(&key) else {
            continue;
        };
        if platform::mode_of(&meta) & 0o077 == 0 {
            continue;
        }
        if platform::chmod(&key, 0o600).is_ok() {
            fixed += 1;
        }
    }
    fixed
}

pub fn force_fix_key_permissions(key_path: &str) -> bool {
    let key_path = platform::expand_path(key_path);
    if std::fs::metadata(&key_path).is_err() {
        return false;
    }
    if !platform::is_windows() {
        let _ = platform::chmod(&key_path, 0o600);
        let pub_path = format!("{key_path}.pub");
        if platform::file_exists(&pub_path) {
            let _ = platform::chmod(&pub_path, 0o644);
        }
        return true;
    }
    restrict_windows_key_acl(&key_path).is_ok()
}

fn restrict_windows_key_acl(key_path: &str) -> Result<(), String> {
    if !platform::is_windows() {
        return Ok(());
    }
    let mut user = std::env::var("USERNAME").unwrap_or_default();
    if user.is_empty() {
        return Err("USERNAME is not set".into());
    }
    if let Ok(domain) = std::env::var("USERDOMAIN") {
        if !domain.is_empty() {
            user = format!("{domain}\\{user}");
        }
    }
    let grant = format!("{user}:F");
    let (out, res) = shell::exec("icacls", &[key_path, "/inheritance:r", "/grant:r", &grant]);
    res.map_err(|e| format!("icacls failed: {e}: {}", out.trim()))
}

pub fn ensure_ssh_dir_permissions() {
    if platform::is_windows() {
        return;
    }
    let dir = platform::ssh_dir();
    let _ = platform::chmod(&dir, 0o700);
    let cfg = format!("{dir}/config");
    if platform::file_exists(&cfg) {
        let _ = platform::chmod(&cfg, 0o600);
    }
}

fn success_patterns() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(concat!(
            "(?i)successfully authenticated|Welcome to GitLab|logged in as|authenticated via|",
            "Hi there,|Welcome to Gitea|You can use git|Welcome to Codeberg|authentication succeeded"
        ))
        .expect("regex")
    })
}

fn user_patterns() -> &'static [Regex; 4] {
    static R: OnceLock<[Regex; 4]> = OnceLock::new();
    R.get_or_init(|| {
        [
            Regex::new(r"Hi there,?\s+([^!\s]+)!").expect("regex"),
            Regex::new(r"Hi\s+([^!,\s]+)[!,]").expect("regex"),
            Regex::new(r"logged in as\s+([\w.@-]+?)\.?(?:\s|$)").expect("regex"),
            Regex::new(r"Welcome to \w+,?\s*@([\w.-]+)!").expect("regex"),
        ]
    })
}

/// Recognizes the greeting of GitHub, GitLab, Bitbucket, Gitea and Codeberg.
pub fn parse_auth_output(output: &str) -> (bool, String) {
    if !success_patterns().is_match(output) {
        return (false, String::new());
    }
    for re in user_patterns() {
        if let Some(c) = re.captures(output) {
            let name = c[1].trim();
            if !name.is_empty() {
                return (true, format!("Successfully authenticated as {name}"));
            }
        }
    }
    (true, "Successfully authenticated".into())
}

/// `ssh -T git@host` with exactly this key (no agent, no ~/.ssh/config).
pub fn test_connection_with_key(host: &str, key_path: &str) -> (bool, String) {
    let mut host = if host.is_empty() {
        "github.com".to_string()
    } else {
        host.to_string()
    };
    fix_all_key_permissions();
    ensure_ssh_dir_permissions();
    let mut args: Vec<String> = [
        "-T",
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        "ConnectTimeout=10",
        "-o",
        "BatchMode=yes",
        "-o",
        "LogLevel=ERROR",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if !key_path.is_empty() {
        let key = platform::expand_path(key_path);
        force_fix_key_permissions(&key);
        args.push("-F".into());
        args.push(if platform::is_windows() {
            "NUL".into()
        } else {
            "/dev/null".into()
        });
        args.extend(
            ["-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none", "-i"]
                .iter()
                .map(|s| s.to_string()),
        );
        args.push(key);
    }
    if let Some((h, port)) = host.clone().split_once(':') {
        if !port.is_empty() {
            host = h.to_string();
            args.push("-p".into());
            args.push(port.to_string());
        }
    }
    args.push(format!("git@{host}"));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (output, res) = shell::exec("ssh", &refs);
    let (ok, msg) = parse_auth_output(&output);
    if ok {
        return (true, msg);
    }
    match res {
        Err(e) => {
            let mut out = output.trim().to_string();
            if out.is_empty() {
                out = format!(
                    "ssh to {host} gave no response ({e}); check network access to SSH port {}",
                    ssh_port_of(&args)
                );
            }
            (false, out)
        }
        Ok(()) => (false, output),
    }
}

fn ssh_port_of(args: &[String]) -> String {
    args.windows(2)
        .find(|w| w[0] == "-p")
        .map(|w| w[1].clone())
        .unwrap_or_else(|| "22".into())
}

fn looks_like_private_key(path: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 64];
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    let head = String::from_utf8_lossy(&buf[..n]);
    head.starts_with("-----BEGIN ") && head.contains("PRIVATE KEY")
}

/// Private keys in ~/.ssh, in directory order sorted by name (like `os.ReadDir`).
pub fn list_private_keys() -> Result<Vec<String>, String> {
    let dir = platform::ssh_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(crate::config::go_io_error("open", &dir, &e)),
    };
    let mut names: Vec<(String, bool)> = entries
        .filter_map(|e| e.ok())
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.file_type().map(|t| t.is_dir()).unwrap_or(false),
            )
        })
        .collect();
    names.sort();
    let exclude = [
        "known_hosts",
        "known_hosts.old",
        "config",
        "authorized_keys",
        "authorized_keys2",
    ];
    Ok(names
        .into_iter()
        .filter(|(n, is_dir)| !is_dir && !exclude.contains(&n.as_str()) && !n.ends_with(".pub"))
        .map(|(n, _)| gopath::join2(&dir, &n))
        .filter(|p| looks_like_private_key(p))
        .collect())
}

pub fn suggest_key_filenames(username: &str, label: &str) -> Vec<String> {
    let mut base = if !username.is_empty() {
        username
    } else {
        label
    }
    .to_string();
    if base.is_empty() {
        base = "github".into();
    }
    let base: String = base
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let mut out: Vec<String> = Vec::new();
    for c in [
        format!("id_ed25519_{base}"),
        format!("id_ecdsa_{base}"),
        format!("id_rsa_{base}"),
        "id_ed25519_github".to_string(),
    ] {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_greetings() {
        assert_eq!(
            parse_auth_output("Hi octo! You've successfully authenticated, but GitHub does not provide shell access."),
            (true, "Successfully authenticated as octo".into())
        );
        assert_eq!(
            parse_auth_output("Welcome to GitLab, @jane!"),
            (true, "Successfully authenticated as jane".into())
        );
        assert_eq!(
            parse_auth_output("authenticated via ssh key.\n\nYou can use git to connect to Bitbucket. Shell access is disabled\nlogged in as bob."),
            (true, "Successfully authenticated as bob".into())
        );
        assert_eq!(
            parse_auth_output(
                "Hi there, alice! You've successfully authenticated with the key named k"
            ),
            (true, "Successfully authenticated as alice".into())
        );
        assert_eq!(
            parse_auth_output("Permission denied (publickey)."),
            (false, String::new())
        );
    }

    #[test]
    fn key_name_suggestions() {
        assert_eq!(
            suggest_key_filenames("", ""),
            vec!["id_ed25519_github", "id_ecdsa_github", "id_rsa_github"]
        );
        assert_eq!(suggest_key_filenames("Jo Doe!", "")[0], "id_ed25519_jodoe");
    }
}
