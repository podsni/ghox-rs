//! Go's `mime.ParseMediaType`, enough for Content-Disposition headers
//! (quoted strings, RFC 2231 extended values and continuations).

use std::collections::{BTreeMap, HashMap};

fn is_tspecial(c: char) -> bool {
    "()<>@,;:\\\"/[]?=".contains(c)
}

fn is_token_char(c: char) -> bool {
    c > ' ' && c < '\x7f' && !is_tspecial(c)
}

fn is_token(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_token_char)
}

fn consume_token(v: &str) -> (&str, &str) {
    let end = v.find(|c: char| !is_token_char(c)).unwrap_or(v.len());
    (&v[..end], &v[end..])
}

/// A token or a quoted string; `None` when malformed.
fn consume_value(v: &str) -> Option<(String, &str)> {
    if !v.starts_with('"') {
        let (t, rest) = consume_token(v);
        return if t.is_empty() {
            None
        } else {
            Some((t.to_string(), rest))
        };
    }
    let mut out = String::new();
    let mut chars = v[1..].char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &v[1 + i + 1..])),
            '\\' if chars.peek().is_some_and(|(_, n)| is_tspecial(*n)) => {
                out.push(chars.next().unwrap().1);
            }
            '\r' | '\n' => return None,
            c => out.push(c),
        }
    }
    None
}

fn consume_param(v: &str) -> Option<(String, String, &str)> {
    let rest = v.trim_start().strip_prefix(';')?.trim_start();
    let (name, rest) = consume_token(rest);
    if name.is_empty() {
        return None;
    }
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let (value, rest) = consume_value(rest)?;
    Some((name.to_lowercase(), value, rest))
}

fn decode_2231(v: &str) -> Option<String> {
    let mut parts = v.splitn(3, '\'');
    let charset = parts.next()?.to_lowercase();
    let _lang = parts.next()?;
    let encoded = parts.next()?;
    if charset != "us-ascii" && charset != "utf-8" {
        return None;
    }
    percent_hex_decode(encoded)
}

fn percent_hex_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Returns the lower-cased media type and its parameters.
pub fn parse_media_type(v: &str) -> Result<(String, HashMap<String, String>), String> {
    let (base, mut rest) = match v.find(';') {
        Some(i) => (&v[..i], &v[i..]),
        None => (v, ""),
    };
    let media_type = base.trim().to_lowercase();
    let (major, minor) = consume_token(&media_type);
    if major.is_empty() {
        return Err("mime: no media type".into());
    }
    if !minor.is_empty() {
        let sub = minor
            .strip_prefix('/')
            .ok_or("mime: expected slash after first token")?;
        if !is_token(sub) {
            return Err("mime: expected token after slash".into());
        }
    }
    let mut params = HashMap::new();
    let mut continuation: HashMap<String, BTreeMap<String, String>> = HashMap::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let Some((key, value, next)) = consume_param(rest) else {
            if rest.trim() == ";" {
                break;
            }
            return Err("mime: invalid media parameter".into());
        };
        let target = match key.find('*') {
            Some(i) => continuation.entry(key[..i].to_string()).or_default(),
            None => {
                if params.contains_key(&key) {
                    return Err("mime: duplicate parameter name".into());
                }
                params.insert(key, value);
                rest = next;
                continue;
            }
        };
        if target.contains_key(&key) {
            return Err("mime: duplicate parameter name".into());
        }
        target.insert(key, value);
        rest = next;
    }
    for (key, pieces) in continuation {
        if let Some(v) = pieces.get(&format!("{key}*")) {
            if let Some(d) = decode_2231(v) {
                params.insert(key, d);
            }
            continue;
        }
        let mut buf = String::new();
        let mut valid = false;
        for n in 0.. {
            if let Some(v) = pieces.get(&format!("{key}*{n}")) {
                valid = true;
                buf.push_str(v);
            } else if let Some(v) = pieces.get(&format!("{key}*{n}*")) {
                let decoded = if n == 0 {
                    decode_2231(v)
                } else {
                    percent_hex_decode(v)
                };
                match decoded {
                    Some(d) => {
                        valid = true;
                        buf.push_str(&d);
                    }
                    None => break,
                }
            } else {
                break;
            }
        }
        if valid {
            params.insert(key, buf);
        }
    }
    Ok((media_type, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dispositions() {
        let (t, p) = parse_media_type(r#"Attachment; FileName="a \"b\".txt";"#).unwrap();
        assert_eq!(t, "attachment");
        assert_eq!(p["filename"], r#"a "b".txt"#);
        let (_, p) = parse_media_type("attachment; filename*0=\"ab\"; filename*1=cd").unwrap();
        assert_eq!(p["filename"], "abcd");
        assert!(parse_media_type("attachment; filename=").is_err());
        assert!(parse_media_type("").is_err());
    }
}
