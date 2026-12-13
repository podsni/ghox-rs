//! Small HTTP GET helper over ureq with Go `net/http`-shaped error texts.

use std::time::Duration;

/// A response of any status (ureq's status errors are turned back into responses).
pub struct Response {
    pub status: u16,
    /// Go's `resp.Status`, e.g. "404 Not Found".
    pub status_line: String,
    /// URL after redirects.
    pub final_url: String,
    pub content_length: Option<u64>,
    pub content_disposition: String,
    inner: ureq::Response,
}

impl Response {
    pub fn into_reader(self) -> Box<dyn std::io::Read + Send + Sync + 'static> {
        self.inner.into_reader()
    }

    pub fn into_string(self) -> std::io::Result<String> {
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut self.into_reader(), &mut buf)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
}

fn agent(timeout: Duration, follow_redirects: bool) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(timeout)
        .redirects(if follow_redirects { 10 } else { 0 })
        .try_proxy_from_env(true)
        .build()
}

/// GET with headers; returns any HTTP status as a response.
pub fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Response, String> {
    get_with(url, headers, timeout, true)
}

pub fn get_with(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    follow: bool,
) -> Result<Response, String> {
    let mut req = agent(timeout, follow).get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(t)) => return Err(transport_error(url, &t)),
    };
    let status = resp.status();
    let text = resp.status_text().to_string();
    let status_line = if text.is_empty() {
        status.to_string()
    } else {
        format!("{status} {text}")
    };
    Ok(Response {
        status,
        status_line,
        final_url: resp.get_url().to_string(),
        content_length: resp
            .header("Content-Length")
            .and_then(|v| v.trim().parse().ok()),
        content_disposition: resp.header("Content-Disposition").unwrap_or("").to_string(),
        inner: resp,
    })
}

/// Formats a transport error like Go's `*url.Error`: `Get "URL": reason`.
fn transport_error(url: &str, t: &ureq::Transport) -> String {
    let addr = url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| (h.to_string(), u.port_or_known_default().unwrap_or(80)))
        })
        .map(|(h, p)| {
            if h.contains(':') {
                format!("[{h}]:{p}")
            } else {
                format!("{h}:{p}")
            }
        })
        .unwrap_or_default();
    let host = addr
        .rsplit_once(':')
        .map(|(h, _)| h.to_string())
        .unwrap_or_default();
    let msg = t.to_string();
    let lower = msg.to_lowercase();
    let reason = if lower.contains("connection refused") {
        format!("dial tcp {addr}: connect: connection refused")
    } else if matches!(t.kind(), ureq::ErrorKind::Dns) {
        format!("dial tcp: lookup {host}: no such host")
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "context deadline exceeded (Client.Timeout exceeded while awaiting headers)".to_string()
    } else if matches!(t.kind(), ureq::ErrorKind::TooManyRedirects) {
        "stopped after 10 redirects".to_string()
    } else {
        // ureq: "Network Error: ...": keep the cause only
        t.message().map(str::to_string).unwrap_or(msg)
    };
    format!("Get {}: {reason}", crate::gojson::go_quote(url))
}

/// Go `encoding/json` first-value decoding with Go's syntax error text.
pub fn decode_json(body: &str) -> Result<serde_json::Value, String> {
    if body.trim().is_empty() {
        return Err("EOF".into());
    }
    let mut it = serde_json::Deserializer::from_str(body).into_iter::<serde_json::Value>();
    match it.next() {
        Some(Ok(v)) => Ok(v),
        Some(Err(e)) => Err(crate::gojson::check_valid(body)
            .err()
            .unwrap_or_else(|| e.to_string())),
        None => Err("EOF".into()),
    }
}

/// Reads a string field of a decoded object (Go zero value when missing or null).
pub fn str_field(v: &serde_json::Value, key: &str, owner: &str) -> Result<String, String> {
    match field(v, key) {
        None | Some(serde_json::Value::Null) => Ok(String::new()),
        Some(serde_json::Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(type_error(other, owner, key, "string")),
    }
}

pub fn int_field(v: &serde_json::Value, key: &str, owner: &str) -> Result<i64, String> {
    match field(v, key) {
        None | Some(serde_json::Value::Null) => Ok(0),
        Some(serde_json::Value::Number(n)) => {
            n.as_i64().ok_or_else(|| format!("json: cannot unmarshal number {n} into Go struct field {owner}.{key} of type int64"))
        }
        Some(other) => Err(type_error(other, owner, key, "int64")),
    }
}

/// Go matches JSON keys to struct fields case-insensitively (exact match first).
pub fn field<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    let obj = v.as_object()?;
    obj.get(key).or_else(|| {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })
}

pub fn type_error(v: &serde_json::Value, owner: &str, key: &str, ty: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {owner}.{key} of type {ty}",
        crate::gojson::kind_name(v)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_first_value_and_errors() {
        assert_eq!(decode_json("").unwrap_err(), "EOF");
        assert!(decode_json("{} trailing").is_ok());
        let v = decode_json(r#"{"Tag_Name":"v1","size":3}"#).unwrap();
        assert_eq!(str_field(&v, "tag_name", "R").unwrap(), "v1");
        assert_eq!(int_field(&v, "size", "R").unwrap(), 3);
        assert_eq!(
            str_field(&v, "size", "R").unwrap_err(),
            "json: cannot unmarshal number into Go struct field R.size of type string"
        );
    }

    #[test]
    #[cfg(unix)] // Windows words a refused connection differently
    fn refused_connection_reads_like_go() {
        let e = get("http://127.0.0.1:1/x", &[], Duration::from_secs(2))
            .err()
            .unwrap();
        assert_eq!(
            e,
            "Get \"http://127.0.0.1:1/x\": dial tcp 127.0.0.1:1: connect: connection refused"
        );
    }
}
