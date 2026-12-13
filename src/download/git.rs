//! Port of `pkg/download/git.go`: files, directories and release assets from
//! GitHub/GitLab URLs.

use super::{from_url, sanitize_filename, Options};
use crate::http::{self, decode_json, int_field, str_field};
use crate::{gopath, platform, ui};
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct GitOptions {
    pub branch: String,
    pub output: String,
    pub output_dir: String,
    pub depth: i64,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ReleaseOptions {
    pub version: String,
    pub asset: String,
    pub output_dir: String,
    pub list_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedGitUrl {
    pub platform: String,
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub file_path: String,
    pub is_directory: bool,
}

fn re(p: &str) -> regex::Regex {
    regex::Regex::new(p).unwrap()
}

static GITHUB_BLOB: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"github\.com/([^/]+)/([^/]+)/blob/([^/]+)/(.+)"));
static GITHUB_RAW: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"^https?://raw\.githubusercontent\.com/([^/]+)/([^/]+)/([^/]+)/(.+)$"));
static GITHUB_TREE: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"github\.com/([^/]+)/([^/]+)/tree/([^/]+)(?:/(.*))?"));
static GITHUB_REPO: LazyLock<regex::Regex> = LazyLock::new(|| re(r"github\.com/([^/]+)/([^/]+)"));
static GITLAB_BLOB: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"gitlab\.com/([^/]+)/([^/]+)/-/blob/([^/]+)/(.+)"));
static GITLAB_TREE: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"gitlab\.com/([^/]+)/([^/]+)/-/tree/([^/]+)(?:/(.*))?"));

pub fn parse_git_url(raw: &str) -> Result<ParsedGitUrl, String> {
    let mut url = raw;
    if let Some(i) = url.find(['?', '#']) {
        url = &url[..i];
    }
    let url = url.trim_end_matches('/');
    let g = |c: &regex::Captures, i: usize| {
        c.get(i).map(|m| m.as_str().to_string()).unwrap_or_default()
    };
    let mk = |platform: &str, c: &regex::Captures, dir: bool, trim: bool| ParsedGitUrl {
        platform: platform.into(),
        owner: g(c, 1),
        repo: g(c, 2),
        branch: g(c, 3),
        file_path: if trim {
            g(c, 4).trim_matches('/').to_string()
        } else {
            g(c, 4)
        },
        is_directory: dir,
    };
    if let Some(c) = GITHUB_BLOB.captures(url) {
        return Ok(mk("github", &c, false, false));
    }
    if let Some(c) = GITHUB_RAW.captures(url) {
        return Ok(mk("github", &c, false, false));
    }
    if let Some(c) = GITHUB_TREE.captures(url) {
        return Ok(mk("github", &c, true, true));
    }
    if let Some(c) = GITHUB_REPO.captures(url) {
        let repo = g(&c, 2);
        return Ok(ParsedGitUrl {
            platform: "github".into(),
            owner: g(&c, 1),
            repo: repo.strip_suffix(".git").unwrap_or(&repo).to_string(),
            is_directory: true, // branch stays empty: the default branch
            ..Default::default()
        });
    }
    if let Some(c) = GITLAB_BLOB.captures(url) {
        return Ok(mk("gitlab", &c, false, false));
    }
    if let Some(c) = GITLAB_TREE.captures(url) {
        return Ok(mk("gitlab", &c, true, true));
    }
    Err(format!("unsupported URL format: {raw} (expected https://github.com/<owner>/<repo>[/blob|tree/<ref>/<path>], https://raw.githubusercontent.com/<owner>/<repo>/<ref>/<path> or https://gitlab.com/<group>/<project>/-/blob|tree/<ref>/<path>)"))
}

pub fn to_raw_url(p: &ParsedGitUrl) -> String {
    match p.platform.as_str() {
        "github" => format!(
            "https://raw.githubusercontent.com/{}/{}/{}/{}",
            p.owner, p.repo, p.branch, p.file_path
        ),
        "gitlab" => format!(
            "https://gitlab.com/{}/{}/-/raw/{}/{}",
            p.owner, p.repo, p.branch, p.file_path
        ),
        _ => String::new(),
    }
}

pub fn git_file(url: &str, opts: &GitOptions) -> Result<(), String> {
    let mut p = parse_git_url(url)?;
    if !opts.branch.is_empty() {
        p.branch = opts.branch.clone();
    }
    if p.is_directory {
        return Err("this URL points to a directory, use 'dlx dir' instead".into());
    }
    if p.branch.is_empty() {
        p.branch = "main".into();
    }
    let raw = to_raw_url(&p);
    let filename = if opts.output.is_empty() {
        gopath::base(&p.file_path)
    } else {
        opts.output.clone()
    };
    ui::show_section("Downloading File");
    ui::show_key_value("Repository", &format!("{}/{}", p.owner, p.repo));
    ui::show_key_value("Branch", &p.branch);
    ui::show_key_value("File", &p.file_path);
    println!();
    from_url(
        &raw,
        &Options {
            output: filename,
            output_dir: opts.output_dir.clone(),
            overwrite: opts.overwrite,
            show_progress: true,
            follow_redirects: true,
            ..Default::default()
        },
    )
}

struct RemoteFile {
    path: String,
    url: String,
}

pub fn git_directory(url: &str, opts: &GitOptions) -> Result<(), String> {
    let mut p = parse_git_url(url)?;
    if !opts.branch.is_empty() {
        p.branch = opts.branch.clone();
    }
    if p.platform != "github" {
        return Err("directory download only supported for GitHub".into());
    }
    ui::show_section("Downloading Directory");
    ui::show_key_value("Repository", &format!("{}/{}", p.owner, p.repo));
    ui::show_key_value(
        "Branch",
        if p.branch.is_empty() {
            "(default)"
        } else {
            &p.branch
        },
    );
    ui::show_key_value("Path", &p.file_path);
    println!();
    let files = fetch_directory_contents(&p, opts.depth)?;
    if files.is_empty() {
        ui::show_warning("No files found in directory");
        return Ok(());
    }
    ui::show_info(&format!("Found {} files", files.len()));
    let output_dir = if opts.output_dir.is_empty() {
        p.repo.clone()
    } else {
        opts.output_dir.clone()
    };
    let mut ok = 0;
    for f in &files {
        let rel = if p.file_path.is_empty() {
            f.path.clone()
        } else {
            f.path
                .strip_prefix(&format!("{}/", p.file_path))
                .unwrap_or(&f.path)
                .to_string()
        };
        let out = gopath::join2(&output_dir, &rel);
        let dir = gopath::dir(&out);
        if let Err(e) = platform::ensure_dir(&dir, 0o755) {
            ui::show_error(&format!(
                "Failed to create directory: {}",
                crate::config::go_io_error("mkdir", &dir, &e)
            ));
            continue;
        }
        let o = Options {
            output: gopath::base(&out),
            output_dir: dir,
            overwrite: opts.overwrite,
            follow_redirects: true,
            ..Default::default()
        };
        match from_url(&f.url, &o) {
            Ok(()) => ok += 1,
            Err(e) => ui::show_error(&format!("Failed to download {}: {e}", f.path)),
        }
    }
    ui::show_success(&format!(
        "Downloaded {ok}/{} files to {output_dir}",
        files.len()
    ));
    Ok(())
}

#[derive(Debug, Clone)]
struct ReleaseAsset {
    name: String,
    size: i64,
    url: String,
}

pub fn git_release(url: &str, opts: &ReleaseOptions) -> Result<(), String> {
    let p = parse_git_url(url)?;
    if p.platform != "github" {
        return Err("release download only supported for GitHub".into());
    }
    ui::show_section("GitHub Release");
    ui::show_key_value("Repository", &format!("{}/{}", p.owner, p.repo));
    let base = crate::update::api_base_url();
    let api = if opts.version.is_empty() {
        format!("{base}/repos/{}/{}/releases/latest", p.owner, p.repo)
    } else {
        format!(
            "{base}/repos/{}/{}/releases/tags/{}",
            p.owner,
            p.repo,
            path_escape(&opts.version)
        )
    };
    let resp = api_get(&api).map_err(|e| format!("failed to fetch release: {e}"))?;
    if resp.status != 200 {
        return Err(format!("release not found: {}", resp.status_line));
    }
    let body = resp
        .into_string()
        .map_err(|e| format!("failed to parse release: {e}"))?;
    let v = decode_json(&body).map_err(|e| format!("failed to parse release: {e}"))?;
    let owner = "struct { TagName string \"json:\\\"tag_name\\\"\"; Name string \"json:\\\"name\\\"\"; PublishedAt string \"json:\\\"published_at\\\"\"; Assets []struct { Name string \"json:\\\"name\\\"\"; Size int64 \"json:\\\"size\\\"\"; BrowserDownloadURL string \"json:\\\"browser_download_url\\\"\" } \"json:\\\"assets\\\"\" }";
    let parse = || -> Result<(String, String, Vec<ReleaseAsset>), String> {
        let tag = str_field(&v, "tag_name", owner)?;
        let published = str_field(&v, "published_at", owner)?;
        let assets = match http::field(&v, "assets") {
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .map(|a| {
                    Ok(ReleaseAsset {
                        name: str_field(a, "name", "Assets")?,
                        size: int_field(a, "size", "Assets")?,
                        url: str_field(a, "browser_download_url", "Assets")?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(other) => return Err(http::type_error(other, "", "assets", "[]struct")),
        };
        Ok((tag, published, assets))
    };
    let (tag, published, assets) = parse().map_err(|e| format!("failed to parse release: {e}"))?;
    ui::show_key_value("Version", &tag);
    if published.len() >= 10 {
        ui::show_key_value("Published", published.get(..10).unwrap_or(&published));
    }
    println!();
    if assets.is_empty() {
        ui::show_warning("No assets found in this release");
        return Ok(());
    }
    let assets: Vec<ReleaseAsset> = if opts.asset.is_empty() {
        assets
    } else {
        let needle = opts.asset.to_lowercase();
        assets
            .into_iter()
            .filter(|a| a.name.to_lowercase().contains(&needle))
            .collect()
    };
    if assets.is_empty() {
        ui::show_warning(&format!("No assets found matching: {}", opts.asset));
        return Ok(());
    }
    println!("{}", ui::primary("Available assets:"));
    for (i, a) in assets.iter().enumerate() {
        println!(
            "  {} {} ({})",
            ui::dim(&format!("[{}]", i + 1)),
            a.name,
            format_size(a.size)
        );
    }
    println!();
    if opts.list_only {
        return Ok(());
    }
    let mut choice = "all".to_string();
    if opts.asset.is_empty() {
        if !ui::stdin_is_terminal() {
            return Err("choose assets with --asset <filter> (or --list to only list them); no terminal to ask".into());
        }
        choice = ui::prompt("Select asset to download (number or 'all')")
            .trim()
            .to_string();
        if choice.is_empty() {
            ui::show_info("Nothing selected");
            return Ok(());
        }
    }
    let to_download: Vec<ReleaseAsset> = if choice.eq_ignore_ascii_case("all") {
        assets
    } else {
        let idx = scan_int(&choice);
        if idx < 1 || idx as usize > assets.len() {
            return Err("invalid selection".into());
        }
        vec![assets[idx as usize - 1].clone()]
    };
    let mut failed = 0;
    for a in &to_download {
        let o = Options {
            output: sanitize_filename(&a.name),
            output_dir: opts.output_dir.clone(),
            show_progress: true,
            follow_redirects: true,
            ..Default::default()
        };
        if let Err(e) = from_url(&a.url, &o) {
            ui::show_error(&format!("Failed to download {}: {e}", a.name));
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!(
            "{failed} of {} asset downloads failed",
            to_download.len()
        ));
    }
    Ok(())
}

/// `fmt.Sscanf(s, "%d", &n)`: a leading optionally signed integer, else 0.
fn scan_int(s: &str) -> i64 {
    let s = s.trim_start();
    let end = s
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '+' || c == '-'))))
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    s[..end].parse().unwrap_or(0)
}

fn api_get(url: &str) -> Result<http::Response, String> {
    http::get(
        url,
        &[
            ("User-Agent", "ghox"),
            ("Accept", "application/vnd.github+json"),
        ],
        Duration::from_secs(30),
    )
}

/// Go's `url.PathEscape`.
pub fn path_escape(s: &str) -> String {
    escape(s, false)
}

/// Go's `url.QueryEscape`.
pub fn query_escape(s: &str) -> String {
    escape(s, true)
}

fn escape(s: &str, query: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~')
            || (!query && matches!(b, b'$' | b'&' | b'+' | b',' | b':' | b';' | b'=' | b'@'));
        if keep {
            out.push(b as char);
        } else if query && b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn contents_api_url(p: &ParsedGitUrl, path: &str) -> String {
    let segs: Vec<String> = path.split('/').map(path_escape).collect();
    let mut url = format!(
        "{}/repos/{}/{}/contents/{}",
        crate::update::api_base_url(),
        path_escape(&p.owner),
        path_escape(&p.repo),
        segs.join("/")
    );
    if !p.branch.is_empty() {
        url.push_str(&format!("?ref={}", query_escape(&p.branch)));
    }
    url
}

fn fetch_directory_contents(p: &ParsedGitUrl, max_depth: i64) -> Result<Vec<RemoteFile>, String> {
    fn walk(
        p: &ParsedGitUrl,
        path: &str,
        depth: i64,
        max: i64,
        files: &mut Vec<RemoteFile>,
    ) -> Result<(), String> {
        if depth > max {
            return Ok(());
        }
        let resp = api_get(&contents_api_url(p, path))?;
        if resp.status != 200 {
            return Err(format!("API error: {}", resp.status_line));
        }
        let body = resp.into_string().map_err(|e| e.to_string())?;
        let not_dir =
            |e: String| format!("{} is not a directory: {e}", crate::gojson::go_quote(path));
        let v = serde_json::from_str::<serde_json::Value>(&body).map_err(|e| {
            not_dir(
                crate::gojson::check_valid(&body)
                    .err()
                    .unwrap_or_else(|| e.to_string()),
            )
        })?;
        let items = match v {
            serde_json::Value::Array(a) => a,
            serde_json::Value::Null => Vec::new(),
            other => {
                return Err(not_dir(format!(
                    "json: cannot unmarshal {} into Go value of type []struct {{ Name string \"json:\\\"name\\\"\"; Path string \"json:\\\"path\\\"\"; Type string \"json:\\\"type\\\"\"; DownloadURL string \"json:\\\"download_url\\\"\" }}",
                    crate::gojson::kind_name(&other)
                )))
            }
        };
        for item in &items {
            let kind = str_field(item, "type", "").map_err(not_dir)?;
            let item_path = str_field(item, "path", "").map_err(not_dir)?;
            if kind == "file" {
                files.push(RemoteFile {
                    path: item_path,
                    url: str_field(item, "download_url", "").map_err(not_dir)?,
                });
            } else if kind == "dir" {
                if let Err(e) = walk(p, &item_path, depth + 1, max, files) {
                    ui::show_warning(&format!("Skipping {item_path}: {e}"));
                }
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(p, &p.file_path, 0, max_depth, &mut files)?;
    Ok(files)
}

pub fn format_size(bytes: i64) -> String {
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", b / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_urls() {
        let p = parse_git_url("https://github.com/o/r/blob/dev/a/b.txt?plain=1").unwrap();
        assert_eq!(
            (p.branch.as_str(), p.file_path.as_str(), p.is_directory),
            ("dev", "a/b.txt", false)
        );
        assert_eq!(
            to_raw_url(&p),
            "https://raw.githubusercontent.com/o/r/dev/a/b.txt"
        );
        let p = parse_git_url("https://github.com/o/r/tree/main/src/").unwrap();
        assert_eq!((p.file_path.as_str(), p.is_directory), ("src", true));
        let p = parse_git_url("https://github.com/o/r.git").unwrap();
        assert_eq!((p.repo.as_str(), p.branch.as_str()), ("r", ""));
        let p = parse_git_url("https://gitlab.com/g/p/-/blob/v1/x.md").unwrap();
        assert_eq!(to_raw_url(&p), "https://gitlab.com/g/p/-/raw/v1/x.md");
        assert!(parse_git_url("https://example.com/x")
            .unwrap_err()
            .starts_with("unsupported URL format: https://example.com/x (expected"));
    }

    #[test]
    fn escapes_like_go() {
        assert_eq!(path_escape("a b/c?d"), "a%20b%2Fc%3Fd");
        assert_eq!(query_escape("feat/x y"), "feat%2Fx+y");
        assert_eq!(scan_int(" 2abc"), 2);
        assert_eq!(scan_int("x"), 0);
        assert_eq!(format_size(1536), "1.5 KB");
    }
}
