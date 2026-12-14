//! Port of `pkg/download`: downloads over HTTP(S) and from Git hosting URLs.

pub mod git;
pub mod mime;

pub use git::*;

use crate::{gopath, http, platform, ui};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub output: String,
    pub output_dir: String,
    pub overwrite: bool,
    pub show_progress: bool,
    pub show_info: bool,
    pub follow_redirects: bool,
    pub user_agent: String,
    pub headers: Vec<(String, String)>,
    pub timeout: Option<Duration>,
}

pub fn default_options() -> Options {
    Options {
        follow_redirects: true,
        user_agent: "ghox".into(),
        timeout: Some(Duration::from_secs(30)),
        ..Default::default()
    }
}

const DEFAULT_HEADER_TIMEOUT: Duration = Duration::from_secs(30);

/// The authority's host[:port] as Go's `url.Parse` reads it from the raw text
/// (the `url` crate would turn `https:///x` into host `x`).
fn raw_host(raw: &str) -> &str {
    let Some(i) = raw.find(':') else { return "" };
    let Some(rest) = raw[i + 1..].strip_prefix("//") else {
        return "";
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    match auth.rfind('@') {
        Some(at) => &auth[at + 1..],
        None => auth,
    }
}

/// Only absolute http(s) URLs with a host are downloaded.
pub fn validate_url(raw: &str) -> Result<(), String> {
    match url::Url::parse(raw) {
        Ok(u) if (u.scheme() == "http" || u.scheme() == "https") && !raw_host(raw).is_empty() => {
            Ok(())
        }
        _ => Err(format!(
            "invalid URL {}: only http:// and https:// URLs are supported",
            crate::gojson::go_quote(raw)
        )),
    }
}

/// Downloads `url` into a temporary file next to the target, then renames it.
pub fn from_url(url: &str, opts: &Options) -> Result<(), String> {
    validate_url(url)?;
    let mut headers: Vec<(&str, &str)> = Vec::new();
    if !opts.user_agent.is_empty() {
        headers.push(("User-Agent", &opts.user_agent));
    }
    for (k, v) in &opts.headers {
        headers.push((k, v));
    }
    if opts.show_info {
        ui::show_info(&format!("URL: {url}"));
    }
    let timeout = opts
        .timeout
        .filter(|t| !t.is_zero())
        .unwrap_or(DEFAULT_HEADER_TIMEOUT);
    let resp = http::get_with(url, &headers, timeout, opts.follow_redirects)
        .map_err(|e| format!("failed to download: {e}"))?;
    if resp.status != 200 {
        return Err(format!("HTTP {}", resp.status_line));
    }
    let filename = if opts.output.is_empty() {
        resolve_filename(url, &resp)
    } else {
        opts.output.clone()
    };
    let mut output_path = filename.clone();
    if !opts.output_dir.is_empty() {
        platform::ensure_dir(&opts.output_dir, 0o755).map_err(|e| {
            format!(
                "failed to create output directory: {}",
                crate::config::go_io_error("mkdir", &opts.output_dir, &e)
            )
        })?;
        output_path = gopath::join2(&opts.output_dir, &filename);
    }
    let dir = gopath::dir(&output_path);
    if dir != "." {
        platform::ensure_dir(&dir, 0o755).map_err(|e| {
            format!(
                "failed to create output directory: {}",
                crate::config::go_io_error("mkdir", &dir, &e)
            )
        })?;
    }
    if !opts.overwrite && platform::file_exists(&output_path) {
        return Err(format!(
            "file already exists: {output_path} (use --overwrite to replace)"
        ));
    }
    let mut tmp = tempfile::Builder::new()
        .prefix(".ghox-download-")
        .rand_bytes(9)
        .tempfile_in(&dir)
        .map_err(|e| {
            format!(
                "failed to create file: {}",
                crate::config::go_io_error("open", &gopath::join2(&dir, ".ghox-download-*"), &e)
            )
        })?;
    let total = resp.content_length.unwrap_or(0);
    let show = opts.show_progress && total > 0 && ui::is_terminal();
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 32 * 1024];
    let mut written: u64 = 0;
    let mut last_print: Option<Instant> = None;
    let mut printed = false;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("failed to write file: {e}"))?;
        written += n as u64;
        if show {
            let now = Instant::now();
            if last_print.is_none_or(|t| now - t >= Duration::from_millis(100)) || written >= total
            {
                last_print = Some(now);
                printed = true;
                let percent = written as f64 / total as f64 * 100.0;
                print!(
                    "\r\x1b[KDownloading: {percent:.1}% ({} / {})",
                    format_bytes(written),
                    format_bytes(total)
                );
                let _ = std::io::stdout().flush();
            }
        }
        if n == 0 {
            break;
        }
        tmp.write_all(&buf[..n])
            .map_err(|e| format!("failed to write file: {e}"))?;
    }
    let tmp_path = tmp.path().to_string_lossy().into_owned();
    if let Err(e) = platform::chmod(&tmp_path, 0o644) {
        if !platform::is_windows() {
            return Err(format!(
                "failed to set file permissions: {}",
                crate::config::go_io_error("chmod", &tmp_path, &e)
            ));
        }
    }
    tmp.persist(&output_path).map_err(|e| {
        format!(
            "failed to save file: rename {tmp_path} {output_path}: {}",
            go_reason(&e.error)
        )
    })?;
    if printed {
        print!("\r\x1b[K");
    }
    ui::show_success(&format!(
        "Downloaded: {output_path} ({})",
        format_bytes(written)
    ));
    Ok(())
}

fn go_reason(e: &std::io::Error) -> String {
    let g = crate::config::go_io_error("x", "", e);
    g.trim_start_matches("x : ").to_string()
}

/// Strips directories so a server cannot choose where the file lands.
pub fn sanitize_filename(name: &str) -> String {
    let name = gopath::url_base(&name.replace('\\', "/"));
    if name == "." || name == ".." || name == "/" {
        return String::new();
    }
    if cfg!(windows) {
        return windows_safe_filename(&name);
    }
    name
}

/// Makes a name creatable on Windows: characters it forbids become `_`, trailing
/// dots and spaces (which Windows silently drops) are removed, and device names
/// such as `CON` or `nul.txt` get a `_` prefix.
pub fn windows_safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        return String::new();
    }
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

fn resolve_filename(request_url: &str, resp: &http::Response) -> String {
    let from_header = filename_from_header(&resp.content_disposition);
    if !from_header.is_empty() {
        return from_header;
    }
    let from_final = filename_from_url(&resp.final_url);
    if !from_final.is_empty() {
        return from_final;
    }
    let from_req = filename_from_url(request_url);
    if !from_req.is_empty() {
        return from_req;
    }
    "download".into()
}

/// The decoded last path segment, or "" for directory-like URLs.
pub fn filename_from_url(raw: &str) -> String {
    let Ok(u) = url::Url::parse(raw) else {
        return String::new();
    };
    let path = percent_encoding::percent_decode_str(u.path())
        .decode_utf8_lossy()
        .into_owned();
    if path.is_empty() || path.ends_with('/') {
        return String::new();
    }
    sanitize_filename(&path)
}

pub fn filename_from_header(header: &str) -> String {
    if header.is_empty() {
        return String::new();
    }
    match mime::parse_media_type(header) {
        Ok((_, params)) => {
            sanitize_filename(params.get("filename").map(String::as_str).unwrap_or(""))
        }
        Err(_) => String::new(),
    }
}

/// "512 B", "1.5 KB", up to GB.
pub fn format_bytes(n: u64) -> String {
    const UNIT: u64 = 1024;
    if n < UNIT {
        return format!("{n} B");
    }
    let (mut div, mut exp) = (UNIT, 0usize);
    let mut m = n / UNIT;
    while m >= UNIT && exp < 2 {
        div *= UNIT;
        exp += 1;
        m /= UNIT;
    }
    format!("{:.1} {}B", n as f64 / div as f64, ['K', 'M', 'G'][exp])
}

/// Downloads each URL, reporting failures and continuing.
pub fn multiple(urls: &[String], opts: &Options) -> Result<(), String> {
    let mut failed = 0;
    for (i, url) in urls.iter().enumerate() {
        ui::show_info(&format!("[{}/{}] {url}", i + 1, urls.len()));
        if let Err(e) = from_url(url, opts) {
            ui::show_error(&format!("Failed to download {url}: {e}"));
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!("{failed} of {} downloads failed", urls.len()));
    }
    ui::show_success(&format!("All {} downloads completed", urls.len()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames() {
        assert_eq!(
            filename_from_url("https://h/a/my%20file.txt?x=1"),
            "my file.txt"
        );
        assert_eq!(filename_from_url("https://h/dir/"), "");
        assert_eq!(filename_from_url("https://h"), "");
        assert_eq!(
            filename_from_header(r#"attachment; filename="../../etc/passwd""#),
            "passwd"
        );
        assert_eq!(filename_from_header(r#"attachment; filename="..""#), "");
        assert_eq!(
            filename_from_header("attachment; filename*=UTF-8''na%C3%AFve.txt"),
            "naïve.txt"
        );
        assert_eq!(
            filename_from_header("attachment; filename=a; filename=b"),
            ""
        );
        assert_eq!(sanitize_filename(r"C:\x\evil.exe"), "evil.exe");
        assert_eq!(windows_safe_filename("a:b*c?.txt"), "a_b_c_.txt");
        assert_eq!(windows_safe_filename("report. "), "report");
        assert_eq!(windows_safe_filename("nul.txt"), "_nul.txt");
        assert_eq!(windows_safe_filename("COM1"), "_COM1");
        assert_eq!(windows_safe_filename("com0"), "com0");
        assert_eq!(windows_safe_filename("console.log"), "console.log");
        assert_eq!(windows_safe_filename("..."), "");
    }

    #[test]
    fn bytes_and_urls() {
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024 * 1024 * 1024), "5120.0 GB");
        assert!(validate_url("ftp://x/y").is_err());
        assert!(validate_url("https:///nohost").is_err());
        assert_eq!(
            validate_url("file.txt").unwrap_err(),
            "invalid URL \"file.txt\": only http:// and https:// URLs are supported"
        );
    }
}
