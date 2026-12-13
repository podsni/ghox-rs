//! Port of `internal/ssh/config.go`: edit `Host` blocks of ~/.ssh/config in place.

use crate::{gopath, platform};
use regex::Regex;
use std::sync::OnceLock;

pub fn ssh_config_path() -> String {
    gopath::join2(&platform::ssh_dir(), "config")
}

/// Adds or replaces `Host <alias>` pointing at `hostname` with `key_path`.
pub fn ensure_config_block(alias: &str, key_path: &str, hostname: &str) -> Result<(), String> {
    let hostname = if hostname.is_empty() {
        "github.com"
    } else {
        hostname
    };
    let dir = platform::ssh_dir();
    let path = ssh_config_path();
    platform::ensure_dir(&dir, 0o700)
        .map_err(|e| format!("failed to create SSH directory: {e}"))?;
    let content = match std::fs::read(&path) {
        Ok(d) => String::from_utf8_lossy(&d).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("failed to read SSH config: {e}")),
    };
    let content = set_host_block(
        &content,
        alias,
        &build_host_block(alias, key_path, hostname),
    );
    write_0600(&path, &content).map_err(|e| format!("failed to write SSH config: {e}"))
}

fn write_0600(path: &str, content: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(content.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, content)
    }
}

/// Replaces the block for `alias` or appends `block` after a blank line.
pub fn set_host_block(content: &str, alias: &str, block: &str) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    if let Some((start, end)) = find_host_block(&lines, alias) {
        let mut updated: Vec<&str> = lines[..start].to_vec();
        updated.extend(block.split('\n'));
        updated.extend(&lines[end..]);
        return updated.join("\n");
    }
    let mut content = content.to_string();
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    if !content.is_empty() {
        content.push('\n');
    }
    format!("{content}{block}\n")
}

fn quote_config_value(v: &str) -> String {
    if (v.contains(' ') || v.contains('\t')) && !v.starts_with('"') {
        format!("\"{v}\"")
    } else {
        v.to_string()
    }
}

pub fn build_host_block(alias: &str, key_path: &str, hostname: &str) -> String {
    format!(
        "Host {alias}\n  HostName {hostname}\n  User git\n  IdentityFile {}\n  IdentitiesOnly yes",
        quote_config_value(&gopath::to_slash(key_path))
    )
}

fn host_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)^\s*Host\s+(.+?)\s*$").expect("regex"))
}

fn section_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)^\s*(Host|Match)(\s|$)").expect("regex"))
}

fn is_host_line_for(line: &str, alias: &str) -> bool {
    match host_line().captures(line) {
        Some(c) => {
            let fields: Vec<&str> = c[1].split_whitespace().collect();
            fields.len() == 1 && fields[0] == alias
        }
        None => false,
    }
}

/// Line range `[start, end)` of the block for exactly `alias` (trailing blanks excluded).
pub fn find_host_block(lines: &[&str], alias: &str) -> Option<(usize, usize)> {
    for (i, line) in lines.iter().enumerate() {
        if !is_host_line_for(line, alias) {
            continue;
        }
        let mut end = lines.len();
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            if section_line().is_match(l) {
                end = j;
                break;
            }
        }
        while end > i + 1 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        return Some((i, end));
    }
    None
}

pub fn contains_host_block(content: &str, alias: &str) -> bool {
    find_host_block(&content.split('\n').collect::<Vec<_>>(), alias).is_some()
}

pub fn remove_host_block(alias: &str) -> Result<(), String> {
    let path = ssh_config_path();
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("failed to read SSH config: {e}")),
    };
    if !contains_host_block(&content, alias) {
        return Ok(());
    }
    write_0600(&path, &remove_host_blocks(&content, alias)).map_err(|e| e.to_string())
}

pub fn remove_host_blocks(content: &str, alias: &str) -> String {
    let mut lines: Vec<&str> = content.split('\n').collect();
    while let Some((start, mut end)) = find_host_block(&lines, alias) {
        if end < lines.len() && lines[end].trim().is_empty() {
            end += 1;
        }
        lines.drain(start..end);
    }
    let result = lines.join("\n");
    let result = result.trim();
    if result.is_empty() {
        String::new()
    } else {
        format!("{result}\n")
    }
}

pub fn get_host_block(alias: &str) -> Result<String, String> {
    let content = std::fs::read_to_string(ssh_config_path()).map_err(|e| e.to_string())?;
    let lines: Vec<&str> = content.split('\n').collect();
    let (s, e) =
        find_host_block(&lines, alias).ok_or_else(|| format!("host block not found: {alias}"))?;
    Ok(lines[s..e].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_replaced_in_place() {
        let base = "Host github.com\n  IdentityFile ~/.ssh/main\n\nHost work\n  HostName old\n\nMatch all\n  X y\n";
        let block = build_host_block("work", "/k/my key", "github.com");
        let out = set_host_block(base, "work", &block);
        assert_eq!(
            out,
            "Host github.com\n  IdentityFile ~/.ssh/main\n\nHost work\n  HostName github.com\n  User git\n  IdentityFile \"/k/my key\"\n  IdentitiesOnly yes\n\nMatch all\n  X y\n"
        );
        let appended = set_host_block("Host a\n  X 1", "b", "Host b");
        assert_eq!(appended, "Host a\n  X 1\n\nHost b\n");
        assert_eq!(set_host_block("", "b", "Host b"), "Host b\n");
        assert!(!contains_host_block("Host work other\n", "work"));
        assert_eq!(
            remove_host_blocks(&out, "work"),
            "Host github.com\n  IdentityFile ~/.ssh/main\n\nMatch all\n  X y\n"
        );
    }
}
