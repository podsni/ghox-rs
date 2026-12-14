//! Port of `internal/platform`: home, config and SSH directories, and path expansion.

use crate::gopath;
use std::env;
use std::path::Path;

pub fn is_windows() -> bool {
    cfg!(windows)
}

/// Go's `runtime.GOOS`.
pub fn goos() -> &'static str {
    match env::consts::OS {
        "macos" => "darwin",
        other => other,
    }
}

/// Go's `runtime.GOARCH`.
pub fn goarch() -> &'static str {
    match env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        other => other,
    }
}

/// The user's home directory (`USERPROFILE` on Windows, `HOME` elsewhere).
pub fn home_dir() -> String {
    if is_windows() {
        if let Ok(h) = env::var("USERPROFILE") {
            if !h.is_empty() {
                return h;
            }
        }
    }
    env::var("HOME").unwrap_or_default()
}

/// Removes the `\\?\` verbatim prefix that `fs::canonicalize` adds on Windows
/// (`\\?\C:\x` becomes `C:\x`, `\\?\UNC\srv\share` becomes `\\srv\share`).
/// Other paths are returned unchanged.
pub fn strip_verbatim(p: &str) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = p.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return rest.to_string();
        }
    }
    p.to_string()
}

/// `filepath.EvalSymlinks`-style resolution that yields an ordinary path on Windows.
pub fn resolve_symlinks(p: &Path) -> std::io::Result<String> {
    std::fs::canonicalize(p).map(|c| strip_verbatim(&c.to_string_lossy()))
}

pub fn ssh_dir() -> String {
    gopath::join2(&home_dir(), ".ssh")
}

/// `%APPDATA%\\<app>` on Windows, `$XDG_CONFIG_HOME/<app>` or `~/.config/<app>` elsewhere.
pub fn config_dir(app: &str) -> String {
    if is_windows() {
        let mut app_data = env::var("APPDATA").unwrap_or_default();
        if app_data.is_empty() {
            app_data = gopath::join(&[home_dir().as_str(), "AppData", "Roaming"]);
        }
        return gopath::join2(&app_data, app);
    }
    let mut config_home = env::var("XDG_CONFIG_HOME").unwrap_or_default();
    if config_home.is_empty() {
        config_home = gopath::join2(&home_dir(), ".config");
    }
    gopath::join2(&config_home, app)
}

pub fn git_credentials_path() -> String {
    gopath::join2(&home_dir(), ".git-credentials")
}

/// Expands `~` and environment variables, then cleans the path.
pub fn normalize_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    gopath::clean(&expand_path(path))
}

/// Expands a leading `~` and `$VAR`/`${VAR}` (`%VAR%` on Windows).
pub fn expand_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    if path.starts_with('~') {
        let home = home_dir();
        if path == "~" {
            return home;
        }
        if path.starts_with("~/") || path.starts_with("~\\") {
            return gopath::join2(&home, &path[2..]);
        }
    }
    if is_windows() {
        expand_windows_env(path)
    } else {
        expand_env(path)
    }
}

fn expand_windows_env(path: &str) -> String {
    let re = regex::Regex::new("%[^%]+%").expect("valid regex");
    re.replace_all(path, |caps: &regex::Captures| {
        let m = &caps[0];
        env::var(&m[1..m.len() - 1]).unwrap_or_else(|_| m.to_string())
    })
    .into_owned()
}

fn is_shell_special(c: u8) -> bool {
    matches!(
        c,
        b'*' | b'#' | b'$' | b'@' | b'!' | b'?' | b'-' | b'0'..=b'9'
    )
}

fn shell_name(s: &[u8]) -> (&[u8], usize) {
    if s[0] == b'{' {
        if s.len() > 2 && is_shell_special(s[1]) && s[2] == b'}' {
            return (&s[1..2], 3);
        }
        for i in 1..s.len() {
            if s[i] == b'}' {
                if i == 1 {
                    return (&[], 2);
                }
                return (&s[1..i], i + 1);
            }
        }
        return (&[], 1);
    }
    if is_shell_special(s[0]) {
        return (&s[0..1], 1);
    }
    let n = s
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
        .count();
    (&s[..n], n)
}

/// Go's `os.ExpandEnv`, byte for byte (unset variables expand to "").
pub fn expand_env(s: &str) -> String {
    let b = s.as_bytes();
    let mut buf: Option<Vec<u8>> = None;
    let mut i = 0;
    let mut j = 0;
    while j < b.len() {
        if b[j] == b'$' && j + 1 < b.len() {
            let out = buf.get_or_insert_with(Vec::new);
            out.extend_from_slice(&b[i..j]);
            let (name, w) = shell_name(&b[j + 1..]);
            if name.is_empty() && w > 0 {
                // invalid syntax: the characters are dropped
            } else if name.is_empty() {
                out.push(b'$');
            } else {
                let key = String::from_utf8_lossy(name);
                out.extend_from_slice(env::var(key.as_ref()).unwrap_or_default().as_bytes());
            }
            j += w;
            i = j + 1;
        }
        j += 1;
    }
    match buf {
        None => s.to_string(),
        Some(mut out) => {
            if i < b.len() {
                out.extend_from_slice(&b[i..]);
            }
            String::from_utf8_lossy(&out).into_owned()
        }
    }
}

/// Creates `path` and its parents with `perm` (ignored on Windows).
pub fn ensure_dir(path: &str, perm: u32) -> std::io::Result<()> {
    if path.is_empty() || path == "." || path == "./" {
        return Ok(());
    }
    mkdir_all(path, perm)
}

#[cfg(unix)]
pub fn mkdir_all(path: &str, perm: u32) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(perm)
        .create(path)
}

#[cfg(not(unix))]
pub fn mkdir_all(path: &str, _perm: u32) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Sets Unix permission bits; a no-op elsewhere.
#[cfg(unix)]
pub fn chmod(path: &str, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub fn chmod(path: &str, _mode: u32) -> std::io::Result<()> {
    std::fs::metadata(path).map(|_| ())
}

/// Permission bits of a file (0 on platforms without them).
#[cfg(unix)]
pub fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
pub fn mode_of(_meta: &std::fs::Metadata) -> u32 {
    0o600
}

/// True when `path` exists (follows symlinks, like `os.Stat`).
pub fn file_exists(path: &str) -> bool {
    !path.is_empty() && Path::new(path).metadata().is_ok()
}

pub fn is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// Go's `os.TempDir`.
pub fn temp_dir() -> String {
    env::temp_dir().to_string_lossy().into_owned()
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn verbatim_prefix_is_stripped() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Users\a\ghox.exe"),
            r"C:\Users\a\ghox.exe"
        );
        assert_eq!(strip_verbatim(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(strip_verbatim(r"\\?\Volume{1234}\x"), r"\\?\Volume{1234}\x");
        assert_eq!(strip_verbatim(r"C:\plain"), r"C:\plain");
        assert_eq!(strip_verbatim("/usr/bin/ghox"), "/usr/bin/ghox");
    }

    #[test]
    fn resolved_paths_are_ordinary_paths() {
        let dir = tempfile::tempdir().unwrap();
        let resolved = resolve_symlinks(dir.path()).unwrap();
        assert!(!resolved.starts_with(r"\\?\"), "{resolved}");
        assert!(Path::new(&resolved).is_dir());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn expand_env_matches_go() {
        // SAFETY of test env: single-threaded access in this test only
        std::env::set_var("GHOX_T_X", "val");
        assert_eq!(expand_env("a/$GHOX_T_X/b"), "a/val/b");
        assert_eq!(expand_env("${GHOX_T_X}c"), "valc");
        assert_eq!(expand_env("cost$"), "cost$");
        assert_eq!(expand_env("${}x"), "x");
        assert_eq!(expand_env("$GHOX_T_UNSET_Y/z"), "/z");
        assert_eq!(expand_env("a$%b"), "a$%b");
    }
}
