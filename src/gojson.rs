//! Go `encoding/json` compatibility: the exact syntax-error texts of Go's
//! scanner, and HTML-safe escaping on output. Both are user-visible (a corrupt
//! config is reported with Go's message; the config file is written as Go wrote it).

/// Go's `quoteChar`.
fn quote_char(c: char) -> String {
    match c {
        '\'' => "'\\''".into(),
        '"' => "'\"'".into(),
        _ => {
            let q = go_quote(&c.to_string());
            format!("'{}'", &q[1..q.len() - 1])
        }
    }
}

/// Go's `strconv.Quote` for the characters JSON input can contain.
pub fn go_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            '\u{FFFD}' => out.push_str("\\ufffd"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Object,
    Array,
}

struct Scanner<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

type ScanResult = Result<(), String>;

fn invalid(c: char, context: &str) -> String {
    format!("invalid character {} {}", quote_char(c), context)
}

const EOF: &str = "unexpected end of JSON input";

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

impl Scanner<'_> {
    fn next(&mut self) -> Option<char> {
        self.chars.next()
    }
    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }
    fn skip_space(&mut self) -> Option<char> {
        while let Some(c) = self.peek() {
            if is_space(c) {
                self.next();
            } else {
                return Some(c);
            }
        }
        None
    }

    fn value(&mut self, context: &str, stack: &mut Vec<Ctx>) -> ScanResult {
        let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
        self.next();
        match c {
            '{' => {
                stack.push(Ctx::Object);
                let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                if c == '}' {
                    self.next();
                    stack.pop();
                    return Ok(());
                }
                loop {
                    let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                    if c != '"' {
                        self.next();
                        return Err(invalid(c, "looking for beginning of object key string"));
                    }
                    self.next();
                    self.string_body()?;
                    let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                    self.next();
                    if c != ':' {
                        return Err(invalid(c, "after object key"));
                    }
                    self.value("looking for beginning of value", stack)?;
                    let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                    self.next();
                    match c {
                        ',' => continue,
                        '}' => {
                            stack.pop();
                            return Ok(());
                        }
                        _ => return Err(invalid(c, "after object key:value pair")),
                    }
                }
            }
            '[' => {
                stack.push(Ctx::Array);
                let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                if c == ']' {
                    self.next();
                    stack.pop();
                    return Ok(());
                }
                loop {
                    self.value("looking for beginning of value", stack)?;
                    let c = self.skip_space().ok_or_else(|| EOF.to_string())?;
                    self.next();
                    match c {
                        ',' => continue,
                        ']' => {
                            stack.pop();
                            return Ok(());
                        }
                        _ => return Err(invalid(c, "after array element")),
                    }
                }
            }
            '"' => self.string_body(),
            '-' | '0'..='9' => self.number(c),
            't' => self.literal("true"),
            'f' => self.literal("false"),
            'n' => self.literal("null"),
            _ => Err(invalid(c, context)),
        }
    }

    fn literal(&mut self, word: &str) -> ScanResult {
        for expected in word.chars().skip(1) {
            let c = self.next().ok_or_else(|| EOF.to_string())?;
            if c != expected {
                return Err(invalid(
                    c,
                    &format!("in literal {word} (expecting {})", quote_char(expected)),
                ));
            }
        }
        Ok(())
    }

    fn string_body(&mut self) -> ScanResult {
        loop {
            let c = self.next().ok_or_else(|| EOF.to_string())?;
            match c {
                '"' => return Ok(()),
                '\\' => {
                    let e = self.next().ok_or_else(|| EOF.to_string())?;
                    match e {
                        'b' | 'f' | 'n' | 'r' | 't' | '\\' | '/' | '"' => {}
                        'u' => {
                            for _ in 0..4 {
                                let h = self.next().ok_or_else(|| EOF.to_string())?;
                                if !h.is_ascii_hexdigit() {
                                    return Err(invalid(h, "in \\u hexadecimal character escape"));
                                }
                            }
                        }
                        other => return Err(invalid(other, "in string escape code")),
                    }
                }
                c if (c as u32) < 0x20 => return Err(invalid(c, "in string literal")),
                _ => {}
            }
        }
    }

    fn number(&mut self, first: char) -> ScanResult {
        let mut c = first;
        if c == '-' {
            c = self.next().ok_or_else(|| EOF.to_string())?;
            if !c.is_ascii_digit() {
                return Err(invalid(c, "in numeric literal"));
            }
        }
        if c != '0' {
            while self.peek().is_some_and(|d| d.is_ascii_digit()) {
                self.next();
            }
        }
        if self.peek() == Some('.') {
            self.next();
            let d = self.next().ok_or_else(|| EOF.to_string())?;
            if !d.is_ascii_digit() {
                return Err(invalid(d, "after decimal point in numeric literal"));
            }
            while self.peek().is_some_and(|d| d.is_ascii_digit()) {
                self.next();
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            self.next();
            let mut d = self.next().ok_or_else(|| EOF.to_string())?;
            if d == '+' || d == '-' {
                d = self.next().ok_or_else(|| EOF.to_string())?;
            }
            if !d.is_ascii_digit() {
                return Err(invalid(d, "in exponent of numeric literal"));
            }
            while self.peek().is_some_and(|d| d.is_ascii_digit()) {
                self.next();
            }
        }
        Ok(())
    }
}

/// Go's `json.Valid` with its error text (`checkValid`).
pub fn check_valid(data: &str) -> Result<(), String> {
    let mut s = Scanner {
        chars: data.chars().peekable(),
    };
    let mut stack = Vec::new();
    s.value("looking for beginning of value", &mut stack)?;
    if let Some(c) = s.skip_space() {
        return Err(invalid(c, "after top-level value"));
    }
    Ok(())
}

/// Replaces `\uXXXX` escapes of unpaired surrogates with `\ufffd`, which
/// is what Go's decoder produces (serde_json rejects them). Input must be valid JSON.
pub fn fix_lone_surrogates(data: &str) -> std::borrow::Cow<'_, str> {
    if !data.contains("\\u") {
        return std::borrow::Cow::Borrowed(data);
    }
    let b = data.as_bytes();
    let hex4 = |i: usize| -> Option<u32> {
        let s = data.get(i..i + 4)?;
        u32::from_str_radix(s, 16).ok()
    };
    let mut out = String::with_capacity(data.len());
    let (mut i, mut last, mut in_str) = (0, 0, false);
    while i < b.len() {
        match b[i] {
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'\\' if in_str => {
                if b.get(i + 1) == Some(&b'u') {
                    let Some(cp) = hex4(i + 2) else {
                        i += 2;
                        continue;
                    };
                    if (0xD800..0xDC00).contains(&cp) {
                        let low = if b.get(i + 6) == Some(&b'\\') && b.get(i + 7) == Some(&b'u') {
                            hex4(i + 8)
                        } else {
                            None
                        };
                        if low.is_some_and(|l| (0xDC00..0xE000).contains(&l)) {
                            i += 12;
                            continue;
                        }
                    }
                    if (0xD800..0xE000).contains(&cp) {
                        out.push_str(&data[last..i]);
                        out.push_str("\\ufffd");
                        last = i + 6;
                    }
                    i += 6;
                } else {
                    i += 2;
                }
            }
            _ => i += 1,
        }
    }
    out.push_str(&data[last..]);
    std::borrow::Cow::Owned(out)
}

/// Escapes `<`, `>`, `&`, U+2028 and U+2029 the way Go's encoder does.
pub fn html_escape(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out
}

/// The JSON kind name Go uses in `UnmarshalTypeError`.
pub fn kind_name(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_errors_match_go() {
        assert_eq!(check_valid("{"), Err(EOF.into()));
        assert_eq!(check_valid(""), Err(EOF.into()));
        assert_eq!(
            check_valid("nope"),
            Err("invalid character 'o' in literal null (expecting 'u')".into())
        );
        assert_eq!(
            check_valid("{x}"),
            Err("invalid character 'x' looking for beginning of object key string".into())
        );
        assert_eq!(
            check_valid("{\"a\":1,}"),
            Err("invalid character '}' looking for beginning of object key string".into())
        );
        assert_eq!(
            check_valid("[1 2]"),
            Err("invalid character '2' after array element".into())
        );
        assert_eq!(
            check_valid("{} x"),
            Err("invalid character 'x' after top-level value".into())
        );
        assert_eq!(
            check_valid("{\"a\" 1}"),
            Err("invalid character '1' after object key".into())
        );
        assert_eq!(
            check_valid("\"a\nb\""),
            Err("invalid character '\\n' in string literal".into())
        );
        assert!(check_valid(" {\"a\": [1, -2.5e3, true, null, \"x\\u00e9\"]} ").is_ok());
    }

    #[test]
    fn html_escape_like_go() {
        assert_eq!(html_escape("\"<a&b>\""), "\"\\u003ca\\u0026b\\u003e\"");
    }
}
