//! Lexical path helpers with Go's `path/filepath` semantics.
//!
//! The Go original builds every path with `filepath.Join`, `Clean`, `Dir` and
//! `Base`; these differ from `std::path` (for example `Join` drops empty
//! elements and cleans `..`). Output paths are user-visible, so they are kept
//! identical.

#[cfg(windows)]
fn is_sep(c: char) -> bool {
    c == '/' || c == '\\'
}
#[cfg(not(windows))]
fn is_sep(c: char) -> bool {
    c == '/'
}

#[cfg(windows)]
pub const SEP: char = '\\';
#[cfg(not(windows))]
pub const SEP: char = '/';

/// Length of a Windows volume prefix: `C:` or `\\host\share`; always 0 elsewhere.
fn volume_len(p: &str) -> usize {
    if cfg!(windows) {
        let b = p.as_bytes();
        if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            return 2;
        }
        return unc_volume_len(p);
    }
    0
}

/// Length of a leading `\\host\share` (also `\\?\C:`), like Go's `volumeNameLen`; 0 if none.
pub fn unc_volume_len(p: &str) -> usize {
    let b = p.as_bytes();
    let sep = |c: u8| c == b'/' || c == b'\\';
    if b.len() < 5 || !sep(b[0]) || !sep(b[1]) || sep(b[2]) || b[2] == b'.' {
        return 0;
    }
    let mut n = 3;
    while n < b.len() - 1 {
        if sep(b[n]) {
            n += 1;
            if sep(b[n]) || b[n] == b'.' {
                return 0;
            }
            while n < b.len() && !sep(b[n]) {
                n += 1;
            }
            return n;
        }
        n += 1;
    }
    0
}

/// `filepath.Clean`.
pub fn clean(path: &str) -> String {
    let vol_len = volume_len(path);
    let rest = &path[vol_len..];
    // a UNC volume keeps its text but always uses backslashes
    let vol = &if vol_len > 2 {
        path[..vol_len].replace('/', "\\")
    } else {
        path[..vol_len].to_string()
    };
    if rest.is_empty() {
        return if vol_len > 2 {
            vol.clone()
        } else {
            format!("{vol}.")
        };
    }
    let rooted = rest.starts_with(is_sep);
    let mut out: Vec<&str> = Vec::new();
    for part in rest.split(is_sep) {
        match part {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|l| *l != "..") {
                    out.pop();
                } else if !rooted {
                    out.push("..");
                }
            }
            p => out.push(p),
        }
    }
    let sep = SEP.to_string();
    let joined = out.join(&sep);
    let mut s = String::from(vol);
    if rooted {
        s.push(SEP);
    }
    s.push_str(&joined);
    if s.len() == vol_len {
        s.push('.');
    }
    s
}

/// `filepath.Join`: empty elements are ignored and the result is cleaned.
pub fn join<S: AsRef<str>>(parts: &[S]) -> String {
    let kept: Vec<&str> = parts
        .iter()
        .map(|p| p.as_ref())
        .filter(|p| !p.is_empty())
        .collect();
    if kept.is_empty() {
        return String::new();
    }
    clean(&kept.join(&SEP.to_string()))
}

/// `filepath.Join(a, b)`.
pub fn join2(a: &str, b: &str) -> String {
    join(&[a, b])
}

/// `filepath.Base`.
pub fn base(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let mut p = path;
    while p.len() > 1 && p.ends_with(is_sep) {
        p = &p[..p.len() - 1];
    }
    let p = &p[volume_len(p)..];
    let start = p.rfind(is_sep).map(|i| i + 1).unwrap_or(0);
    let b = &p[start..];
    if b.is_empty() {
        return SEP.to_string();
    }
    b.to_string()
}

/// `filepath.Dir`.
pub fn dir(path: &str) -> String {
    let vol_len = volume_len(path);
    let vol = &path[..vol_len];
    let mut i = path.len();
    while i > vol_len && !path[..i].ends_with(is_sep) {
        i -= 1;
    }
    let d = clean(&path[vol_len..i]);
    if d == "." && vol_len > 0 {
        return vol.to_string();
    }
    format!("{vol}{d}")
}

/// `filepath.ToSlash`.
pub fn to_slash(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_string()
    }
}

/// `path.Base` (always slash-separated, used for URLs).
pub fn url_base(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".into();
    }
    match trimmed.rfind('/') {
        Some(i) => trimmed[i + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn clean_matches_go() {
        for (input, want) in [
            ("", "."),
            ("a/b/../c", "a/c"),
            ("/../a", "/a"),
            ("../../a", "../../a"),
            ("a//b/./c/", "a/b/c"),
            ("/", "/"),
            ("a/..", "."),
        ] {
            assert_eq!(clean(input), want, "clean({input:?})");
        }
    }

    #[test]
    fn join_base_dir() {
        assert_eq!(join(&["/home/u", "", ".ssh", "id"]), "/home/u/.ssh/id");
        assert_eq!(join::<&str>(&[]), "");
        assert_eq!(base("/a/b/"), "b");
        assert_eq!(base("/"), "/");
        assert_eq!(base(""), ".");
        assert_eq!(dir("/a/b"), "/a");
        assert_eq!(dir("b"), ".");
        assert_eq!(dir("/"), "/");
        assert_eq!(url_base("/x/y.txt"), "y.txt");
    }
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    #[test]
    fn unc_volumes_match_go() {
        assert_eq!(unc_volume_len(r"\\host\share\dir"), 12);
        assert_eq!(unc_volume_len(r"\\host\share"), 12);
        assert_eq!(unc_volume_len(r"//host/share/x"), 12);
        assert_eq!(unc_volume_len(r"\\?\C:\Users\a"), 6);
        assert_eq!(unc_volume_len(r"\\host"), 0);
        assert_eq!(unc_volume_len(r"\\.\pipe\x"), 0);
        assert_eq!(unc_volume_len(r"\\\x\y"), 0);
        assert_eq!(unc_volume_len(r"C:\x"), 0);
        assert_eq!(unc_volume_len("/usr/bin"), 0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_unc_and_verbatim_paths_survive_clean() {
        assert_eq!(clean(r"\\host\share\a\..\b"), r"\\host\share\b");
        assert_eq!(clean(r"\\host\share"), r"\\host\share");
        assert_eq!(
            clean(r"\\?\C:\Users\a\ghox.exe"),
            r"\\?\C:\Users\a\ghox.exe"
        );
        assert_eq!(dir(r"\\?\C:\Users\a\ghox.exe"), r"\\?\C:\Users\a");
        assert_eq!(dir(r"\\host\share\x"), r"\\host\share\");
        assert_eq!(base(r"\\host\share\x\y.exe"), "y.exe");
        assert_eq!(join2(r"\\host\share", "x"), r"\\host\share\x");
        assert_eq!(clean(r"C:\a\..\.."), r"C:\");
    }
}
