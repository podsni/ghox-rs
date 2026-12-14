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
    let file = match ConfigFile::load(&path) {
        Ok(f) => f.unwrap_or_default(),
        Err(e) => return Err(format!("failed to read SSH config: {e}")),
    };
    let edited = set_host_block(
        &file.text,
        alias,
        &build_host_block(alias, key_path, hostname),
    );
    file.save(&path, &edited)
        .map_err(|e| format!("failed to write SSH config: {e}"))
}

/// First char of the private-use range that stands for one byte that is not valid UTF-8.
const RAW_BYTE_BASE: u32 = 0xF700;

/// Decodes bytes into text without losing any: invalid UTF-8 bytes become
/// private-use characters that `encode_lossless` turns back into the same bytes.
fn decode_lossless(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                out.push_str(&String::from_utf8_lossy(good));
                let n = e.error_len().unwrap_or(bad.len());
                for b in &bad[..n] {
                    out.push(char::from_u32(RAW_BYTE_BASE + u32::from(*b)).unwrap_or('\u{FFFD}'));
                }
                rest = &bad[n..];
            }
        }
    }
}

fn encode_lossless(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match u32::from(c).checked_sub(RAW_BYTE_BASE) {
            Some(b) if b <= 0xFF => out.push(b as u8),
            _ => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out
}

/// An ssh config read for editing: `text` always uses `\n` line ends, and the
/// original byte-order mark and CRLF line endings are put back when saving.
#[derive(Default)]
struct ConfigFile {
    text: String,
    crlf: bool,
    bom: bool,
}

impl ConfigFile {
    /// `Ok(None)` when the file does not exist.
    fn load(path: &str) -> std::io::Result<Option<ConfigFile>> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut text = decode_lossless(&bytes);
        let bom = text.starts_with('\u{feff}');
        if bom {
            text.remove(0);
        }
        // only a file that is CRLF throughout is converted back; mixed files stay as they are
        let crlf = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
        if crlf {
            text = text.replace("\r\n", "\n");
        }
        Ok(Some(ConfigFile { text, crlf, bom }))
    }

    fn save(&self, path: &str, edited: &str) -> std::io::Result<()> {
        let mut text = if self.crlf {
            edited.replace('\n', "\r\n")
        } else {
            edited.to_string()
        };
        if self.bom {
            text.insert(0, '\u{feff}');
        }
        write_config(path, &encode_lossless(&text))
    }
}

/// Writes through a temporary file so an interruption cannot truncate the config.
/// A symlinked config (dotfile managers) is written at its target, and an
/// existing file keeps its permissions; new files are 0600.
fn write_config(path: &str, data: &[u8]) -> std::io::Result<()> {
    let target = platform::resolve_symlinks(std::path::Path::new(path)).unwrap_or(path.to_string());
    let mode = std::fs::metadata(&target)
        .map(|m| platform::mode_of(&m))
        .unwrap_or(0o600);
    match crate::config::write_atomic(&target, data, mode, ".ssh-config-") {
        Ok(()) => Ok(()),
        // a directory we cannot create files in, but a config we may still write
        Err(_) => std::fs::write(&target, data),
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
    let file = match ConfigFile::load(&path) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(()),
        Err(e) => return Err(format!("failed to read SSH config: {e}")),
    };
    if !contains_host_block(&file.text, alias) {
        return Ok(());
    }
    file.save(&path, &remove_host_blocks(&file.text, alias))
        .map_err(|e| e.to_string())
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
    let file = ConfigFile::load(&ssh_config_path())
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "open ".to_string() + &ssh_config_path() + ": no such file or directory")?;
    let lines: Vec<&str> = file.text.split('\n').collect();
    let (s, e) =
        find_host_block(&lines, alias).ok_or_else(|| format!("host block not found: {alias}"))?;
    Ok(lines[s..e].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_utf8_bytes_survive_an_edit() {
        let original: &[u8] = b"# caf\xe9 \xff\xfe\nHost a\n  HostName x\n";
        let text = decode_lossless(original);
        assert_eq!(encode_lossless(&text), original);
        assert_eq!(
            encode_lossless("Host \u{e9}\u{4e16}\n"),
            "Host \u{e9}\u{4e16}\n".as_bytes()
        );
    }

    #[test]
    fn crlf_and_bom_are_preserved_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").to_string_lossy().into_owned();
        std::fs::write(
            &path,
            b"\xef\xbb\xbfHost a\r\n  HostName x\r\n\r\nHost b\r\n  User u\r\n",
        )
        .unwrap();
        let file = ConfigFile::load(&path).unwrap().unwrap();
        assert!(file.crlf && file.bom);
        assert!(!file.text.contains('\r'));
        let edited = set_host_block(&file.text, "a", &build_host_block("a", "/k/a", "h.example"));
        file.save(&path, &edited).unwrap();
        let written = std::fs::read(&path).unwrap();
        let s = String::from_utf8(written).unwrap();
        assert!(s.starts_with('\u{feff}'));
        assert_eq!(s.matches("\r\n").count(), s.matches('\n').count(), "{s:?}");
        assert!(s.contains("  HostName h.example\r\n"));
        assert!(s.contains("Host b\r\n  User u\r\n"));
    }

    #[test]
    fn mixed_line_endings_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").to_string_lossy().into_owned();
        std::fs::write(&path, b"Host a\r\n  X 1\nHost b\n  Y 2\n").unwrap();
        let file = ConfigFile::load(&path).unwrap().unwrap();
        assert!(!file.crlf);
        file.save(&path, &file.text).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"Host a\r\n  X 1\nHost b\n  Y 2\n"
        );
    }

    #[test]
    fn missing_config_loads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nope").to_string_lossy().into_owned();
        assert!(ConfigFile::load(&path).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_config_is_edited_at_its_target() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("dotfiles-config");
        std::fs::write(&target, "Host a\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        let link = dir.path().join("config");
        symlink(&target, &link).unwrap();
        write_config(link.to_str().unwrap(), b"Host b\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), b"Host b\n");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640, "an existing file keeps its permissions");
        // new files are private
        let fresh = dir.path().join("fresh");
        write_config(fresh.to_str().unwrap(), b"x").unwrap();
        let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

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
