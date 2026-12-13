//! Port of `internal/update/github.go`: the releases API client.

use super::{parse_version, ERR_DOWNLOAD_FAILED, ERR_NETWORK, ERR_NO_RELEASES};
use crate::http::{self, decode_json, int_field, str_field};
use std::io::{Read, Write};
use std::time::Duration;

pub const DEFAULT_GITHUB_API: &str = "https://api.github.com";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub download_url: String,
    pub size: i64,
    pub content_type: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Normalized version ("1.2.3"), or the tag when it does not parse.
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub published_at: String,
    pub html_url: String,
    pub assets: Vec<Asset>,
}

/// The API base: `GHOX_GITHUB_API` (for mirrors and tests) or api.github.com.
pub fn api_base_url() -> String {
    let v = std::env::var("GHOX_GITHUB_API").unwrap_or_default();
    let v = v.trim().trim_end_matches('/');
    if v.is_empty() {
        DEFAULT_GITHUB_API.to_string()
    } else {
        v.to_string()
    }
}

fn parse_release(v: &serde_json::Value) -> Result<ReleaseInfo, String> {
    const OWNER: &str = "ReleaseInfo";
    let assets = match http::field(v, "assets") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|a| {
                if !a.is_object() && !a.is_null() {
                    return Err(http::type_error(a, OWNER, "assets", "update.Asset"));
                }
                Ok(Asset {
                    name: str_field(a, "name", "Asset")?,
                    download_url: str_field(a, "browser_download_url", "Asset")?,
                    size: int_field(a, "size", "Asset")?,
                    content_type: str_field(a, "content_type", "Asset")?,
                })
            })
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(http::type_error(other, OWNER, "assets", "[]update.Asset")),
    };
    if !v.is_object() {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type update.ReleaseInfo",
            crate::gojson::kind_name(v)
        ));
    }
    let published_at = str_field(v, "published_at", OWNER)?;
    if !published_at.is_empty() && chrono::DateTime::parse_from_rfc3339(&published_at).is_err() {
        return Err(format!(
            "parsing time {} as \"2006-01-02T15:04:05Z07:00\": cannot parse",
            crate::gojson::go_quote(&published_at)
        ));
    }
    let tag_name = str_field(v, "tag_name", OWNER)?;
    Ok(ReleaseInfo {
        version: parse_version(&tag_name)
            .map(|v| v.to_string())
            .unwrap_or_else(|_| tag_name.clone()),
        name: str_field(v, "name", OWNER)?,
        body: str_field(v, "body", OWNER)?,
        html_url: str_field(v, "html_url", OWNER)?,
        published_at,
        tag_name,
        assets,
    })
}

pub struct GitHubClient {
    pub base_url: String,
}

impl Default for GitHubClient {
    fn default() -> Self {
        GitHubClient {
            base_url: api_base_url(),
        }
    }
}

const API_HEADERS: [(&str, &str); 2] = [
    ("Accept", "application/vnd.github.v3+json"),
    ("User-Agent", "ghox-updater"),
];

impl GitHubClient {
    pub fn get_latest_release(&self, owner: &str, repo: &str) -> Result<ReleaseInfo, String> {
        let url = format!("{}/repos/{owner}/{repo}/releases/latest", self.base_url);
        let resp = http::get(&url, &API_HEADERS, DEFAULT_TIMEOUT)
            .map_err(|e| format!("{ERR_NETWORK}: {e}"))?;
        if resp.status == 404 {
            return Err(format!("{ERR_NO_RELEASES} for {owner}/{repo}"));
        }
        if resp.status != 200 {
            return Err(format!("{ERR_NETWORK}: HTTP {}", resp.status));
        }
        let body = resp
            .into_string()
            .map_err(|e| format!("failed to parse release info: {e}"))?;
        decode_json(&body)
            .and_then(|v| parse_release(&v))
            .map_err(|e| format!("failed to parse release info: {e}"))
    }

    pub fn get_releases(
        &self,
        owner: &str,
        repo: &str,
        limit: usize,
    ) -> Result<Vec<ReleaseInfo>, String> {
        let url = format!(
            "{}/repos/{owner}/{repo}/releases?per_page={limit}",
            self.base_url
        );
        let resp = http::get(&url, &API_HEADERS, DEFAULT_TIMEOUT)
            .map_err(|e| format!("{ERR_NETWORK}: {e}"))?;
        if resp.status != 200 {
            return Err(format!("{ERR_NETWORK}: HTTP {}", resp.status));
        }
        let body = resp
            .into_string()
            .map_err(|e| format!("failed to parse releases: {e}"))?;
        let v = decode_json(&body).map_err(|e| format!("failed to parse releases: {e}"))?;
        match v {
            serde_json::Value::Null => Ok(Vec::new()),
            serde_json::Value::Array(items) => items
                .iter()
                .map(parse_release)
                .collect::<Result<_, _>>()
                .map_err(|e| format!("failed to parse releases: {e}")),
            other => Err(format!(
                "failed to parse releases: json: cannot unmarshal {} into Go value of type []update.ReleaseInfo",
                crate::gojson::kind_name(&other)
            )),
        }
    }

    /// Downloads an asset to `dest`, reporting (current, total) when the size is known.
    pub fn download_asset(
        &self,
        asset: &Asset,
        dest: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), String> {
        let fail = |e: String| format!("{ERR_DOWNLOAD_FAILED}: {e}");
        let headers = [
            ("Accept", "application/octet-stream"),
            ("User-Agent", "ghox-updater"),
        ];
        let resp = http::get(&asset.download_url, &headers, DOWNLOAD_TIMEOUT).map_err(fail)?;
        if resp.status != 200 {
            return Err(fail(format!("HTTP {}", resp.status)));
        }
        let total = resp.content_length.unwrap_or(0);
        let mut out = std::fs::File::create(dest)
            .map_err(|e| fail(crate::config::go_io_error("open", dest, &e)))?;
        let mut reader = resp.into_reader();
        let mut buf = [0u8; 32 * 1024];
        let mut current = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| fail(e.to_string()))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| fail(e.to_string()))?;
            current += n as u64;
            if total > 0 {
                progress(current, total);
            }
        }
        out.sync_all().map_err(|e| fail(e.to_string()))?;
        Ok(())
    }

    /// The checksums file of a release, or "" when it has none.
    pub fn download_checksums(&self, release: &ReleaseInfo) -> Result<String, String> {
        let Some(asset) = release.assets.iter().find(|a| {
            matches!(
                a.name.as_str(),
                "checksums.txt" | "SHA256SUMS" | "sha256sums.txt"
            )
        }) else {
            return Ok(String::new());
        };
        let resp = http::get(
            &asset.download_url,
            &[("User-Agent", "ghox-updater")],
            DEFAULT_TIMEOUT,
        )?;
        if resp.status != 200 {
            return Err(format!(
                "failed to download checksums: HTTP {}",
                resp.status
            ));
        }
        resp.into_string().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_json() {
        let v = decode_json(r#"{"tag_name":"v1.2.0","name":"n","assets":[{"name":"a","browser_download_url":"u","size":5}]}"#).unwrap();
        let r = parse_release(&v).unwrap();
        assert_eq!((r.version.as_str(), r.assets[0].size), ("1.2.0", 5));
        let v = decode_json(r#"{"tag_name":"nightly"}"#).unwrap();
        assert_eq!(parse_release(&v).unwrap().version, "nightly");
    }
}
