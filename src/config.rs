//! Port of `internal/config`: the JSON configuration and its atomic, owner-only storage.
//!
//! The file layout is shared with the Go ghox (same path, keys, key order and
//! escaping), so either binary can read what the other wrote. Decoding follows
//! Go's `encoding/json`: keys match case-insensitively, `null` leaves the zero
//! value, unknown keys are ignored, and errors carry Go's wording.

use crate::{gojson, gopath, platform};
use serde::Serialize;
use serde_json::{Map, Value};
use std::io::Write;

pub const APP_DIR_NAME: &str = "ghox";
/// Configuration directories of earlier names of this tool, migrated on first run.
pub const LEGACY_DIR_NAMES: [&str; 2] = ["ghe", "github-switch"];

fn is_empty(s: &str) -> bool {
    s.is_empty()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SshConfig {
    #[serde(rename = "keyPath")]
    pub key_path: String,
    #[serde(rename = "hostAlias", skip_serializing_if = "is_empty")]
    pub host_alias: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TokenConfig {
    pub username: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PlatformConfig {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub domain: String,
    #[serde(rename = "apiUrl", skip_serializing_if = "is_empty")]
    pub api_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Account {
    pub name: String,
    #[serde(rename = "gitUserName", skip_serializing_if = "is_empty")]
    pub git_user_name: String,
    #[serde(rename = "gitEmail", skip_serializing_if = "is_empty")]
    pub git_email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SshConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<TokenConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<PlatformConfig>,
}

impl Account {
    /// The platform type, "github" when unset.
    pub fn platform_type(&self) -> String {
        match &self.platform {
            Some(p) if !p.kind.is_empty() => p.kind.clone(),
            _ => "github".into(),
        }
    }

    pub fn domain(&self) -> String {
        self.platform
            .as_ref()
            .map(|p| p.domain.clone())
            .unwrap_or_default()
    }

    pub fn api_url(&self) -> String {
        self.platform
            .as_ref()
            .map(|p| p.api_url.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HealthStatus {
    #[serde(rename = "accountName")]
    pub account_name: String,
    #[serde(rename = "sshValid", skip_serializing_if = "Option::is_none")]
    pub ssh_valid: Option<bool>,
    #[serde(rename = "sshError", skip_serializing_if = "is_empty")]
    pub ssh_error: String,
    #[serde(rename = "tokenValid", skip_serializing_if = "Option::is_none")]
    pub token_valid: Option<bool>,
    #[serde(rename = "tokenError", skip_serializing_if = "is_empty")]
    pub token_error: String,
    #[serde(rename = "tokenExpiry", skip_serializing_if = "is_empty")]
    pub token_expiry: String,
    #[serde(rename = "lastChecked")]
    pub last_checked: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ActivityLogEntry {
    pub timestamp: String,
    pub action: String,
    #[serde(rename = "accountName")]
    pub account_name: String,
    #[serde(rename = "repoPath", skip_serializing_if = "is_empty")]
    pub repo_path: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub method: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub platform: String,
    pub success: bool,
    #[serde(skip_serializing_if = "is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AppConfig {
    pub accounts: Vec<Account>,
    #[serde(rename = "activityLog", skip_serializing_if = "Vec::is_empty")]
    pub activity_log: Vec<ActivityLogEntry>,
    #[serde(rename = "healthChecks", skip_serializing_if = "Vec::is_empty")]
    pub health_checks: Vec<HealthStatus>,
    #[serde(rename = "lastHealthCheck", skip_serializing_if = "is_empty")]
    pub last_health_check: String,
}

// ---- decoding with Go semantics -------------------------------------------------

struct Decoder {
    first_error: Option<String>,
}

/// Go 1.27 names the top-level type and the full path, array indices included.
impl Decoder {
    fn type_error(&mut self, v: &Value, path: &str, ty: &str) {
        if self.first_error.is_none() {
            self.first_error = Some(format!(
                "json: cannot unmarshal {} into Go struct field AppConfig.{path} of type {ty}",
                gojson::kind_name(v)
            ));
        }
    }

    /// An array element of the wrong kind (Go omits "Go struct field" here).
    fn element_error(&mut self, v: &Value, path: &str, ty: &str) {
        if self.first_error.is_none() {
            self.first_error = Some(format!(
                "json: cannot unmarshal {} into AppConfig.{path} of type {ty}",
                gojson::kind_name(v)
            ));
        }
    }

    /// Looks a key up the way Go does: exact match first, then case-insensitive.
    /// The last key matching `name` case-insensitively wins, as in Go.
    fn field<'v>(obj: &'v Map<String, Value>, name: &str) -> Option<(&'v str, &'v Value)> {
        obj.iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(k, v)| (k.as_str(), v))
    }

    fn string(&mut self, obj: &Map<String, Value>, key: &str, path: &str) -> String {
        match Self::field(obj, key) {
            None | Some((_, Value::Null)) => String::new(),
            Some((_, Value::String(s))) => s.clone(),
            Some((key, v)) => {
                self.type_error(v, &join_path(path, key), "string");
                String::new()
            }
        }
    }

    fn boolean(&mut self, obj: &Map<String, Value>, key: &str, path: &str) -> Option<bool> {
        match Self::field(obj, key) {
            None | Some((_, Value::Null)) => None,
            Some((_, Value::Bool(b))) => Some(*b),
            Some((key, v)) => {
                self.type_error(v, &join_path(path, key), "bool");
                None
            }
        }
    }

    fn object<'v>(
        &mut self,
        obj: &'v Map<String, Value>,
        key: &str,
        path: &str,
        ty: &str,
    ) -> Option<&'v Map<String, Value>> {
        match Self::field(obj, key) {
            None | Some((_, Value::Null)) => None,
            Some((_, Value::Object(m))) => Some(m),
            Some((key, v)) => {
                self.type_error(v, &join_path(path, key), ty);
                None
            }
        }
    }

    fn array<'v>(
        &mut self,
        obj: &'v Map<String, Value>,
        key: &str,
        ty: &str,
    ) -> Option<(&'v str, &'v Vec<Value>)> {
        match Self::field(obj, key) {
            None | Some((_, Value::Null)) => None,
            Some((k, Value::Array(a))) => Some((k, a)),
            Some((key, v)) => {
                self.type_error(v, key, ty);
                None
            }
        }
    }

    /// The objects of an array; wrong-kind elements are reported and skipped
    /// (Go keeps a zero value in their place).
    fn elements<'v>(
        &mut self,
        arr: &'v [Value],
        key: &str,
        ty: &str,
    ) -> Vec<(String, Option<&'v Map<String, Value>>)> {
        let mut out = Vec::with_capacity(arr.len());
        for (i, v) in arr.iter().enumerate() {
            let path = format!("{key}.{i}");
            let obj = match v {
                Value::Object(m) => Some(m),
                Value::Null => None,
                other => {
                    self.element_error(other, &path, ty);
                    None
                }
            };
            out.push((path, obj));
        }
        out
    }

    fn account(&mut self, m: &Map<String, Value>, p: &str) -> Account {
        let mut acc = Account {
            name: self.string(m, "name", p),
            git_user_name: self.string(m, "gitUserName", p),
            git_email: self.string(m, "gitEmail", p),
            ..Default::default()
        };
        let path = format!("{p}.ssh");
        if let Some(o) = self.object(m, "ssh", p, "config.SshConfig") {
            acc.ssh = Some(SshConfig {
                key_path: self.string(o, "keyPath", &path),
                host_alias: self.string(o, "hostAlias", &path),
            });
        }
        let path = format!("{p}.token");
        if let Some(o) = self.object(m, "token", p, "config.TokenConfig") {
            acc.token = Some(TokenConfig {
                username: self.string(o, "username", &path),
                token: self.string(o, "token", &path),
            });
        }
        let path = format!("{p}.platform");
        if let Some(o) = self.object(m, "platform", p, "config.PlatformConfig") {
            acc.platform = Some(PlatformConfig {
                kind: self.string(o, "type", &path),
                domain: self.string(o, "domain", &path),
                api_url: self.string(o, "apiUrl", &path),
            });
        }
        acc
    }

    fn app_config(&mut self, m: &Map<String, Value>) -> AppConfig {
        let mut cfg = AppConfig::default();
        if let Some((key, arr)) = self.array(m, "accounts", "[]config.Account") {
            for (p, o) in self.elements(arr, key, "config.Account") {
                cfg.accounts
                    .push(o.map(|o| self.account(o, &p)).unwrap_or_default());
            }
        }
        if let Some((key, arr)) = self.array(m, "activityLog", "[]config.ActivityLogEntry") {
            for (p, o) in self.elements(arr, key, "config.ActivityLogEntry") {
                let Some(o) = o else {
                    cfg.activity_log.push(ActivityLogEntry::default());
                    continue;
                };
                cfg.activity_log.push(ActivityLogEntry {
                    timestamp: self.string(o, "timestamp", &p),
                    action: self.string(o, "action", &p),
                    account_name: self.string(o, "accountName", &p),
                    repo_path: self.string(o, "repoPath", &p),
                    method: self.string(o, "method", &p),
                    platform: self.string(o, "platform", &p),
                    success: self.boolean(o, "success", &p).unwrap_or(false),
                    error: self.string(o, "error", &p),
                });
            }
        }
        if let Some((key, arr)) = self.array(m, "healthChecks", "[]config.HealthStatus") {
            for (p, o) in self.elements(arr, key, "config.HealthStatus") {
                let Some(o) = o else {
                    cfg.health_checks.push(HealthStatus::default());
                    continue;
                };
                cfg.health_checks.push(HealthStatus {
                    account_name: self.string(o, "accountName", &p),
                    ssh_valid: self.boolean(o, "sshValid", &p),
                    ssh_error: self.string(o, "sshError", &p),
                    token_valid: self.boolean(o, "tokenValid", &p),
                    token_error: self.string(o, "tokenError", &p),
                    token_expiry: self.string(o, "tokenExpiry", &p),
                    last_checked: self.string(o, "lastChecked", &p),
                });
            }
        }
        cfg.last_health_check = self.string(m, "lastHealthCheck", "");
        cfg
    }
}

fn join_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

/// Why a configuration could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Go's `*json.SyntaxError` / `*json.UnmarshalTypeError` text.
    Invalid(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Invalid(s) => f.write_str(s),
        }
    }
}

/// Decodes a configuration with Go's `json.Unmarshal` semantics.
pub fn decode(text: &str) -> Result<AppConfig, DecodeError> {
    gojson::check_valid(text).map_err(DecodeError::Invalid)?;
    let value: Value = serde_json::from_str(&gojson::fix_lone_surrogates(text))
        .map_err(|e| DecodeError::Invalid(e.to_string()))?;
    let mut d = Decoder { first_error: None };
    let cfg = match &value {
        Value::Object(m) => d.app_config(m),
        Value::Null => AppConfig::default(),
        other => {
            return Err(DecodeError::Invalid(format!(
                "json: cannot unmarshal {} into Go value of type config.AppConfig",
                gojson::kind_name(other)
            )))
        }
    };
    match d.first_error {
        Some(e) => Err(DecodeError::Invalid(e)),
        None => Ok(cfg),
    }
}

/// Serializes like Go's `json.MarshalIndent(cfg, "", "  ")` plus a newline.
pub fn encode(cfg: &AppConfig) -> String {
    let json = serde_json::to_string_pretty(cfg).unwrap_or_else(|_| "{}".into());
    format!("{}\n", gojson::html_escape(&json))
}

/// Loads and saves the configuration file.
#[derive(Debug, Clone)]
pub struct Manager {
    primary_path: String,
    legacy_paths: Vec<String>,
}

impl Default for Manager {
    fn default() -> Self {
        Self::new()
    }
}

impl Manager {
    pub fn new() -> Self {
        let legacy = LEGACY_DIR_NAMES
            .iter()
            .map(|n| gopath::join2(&platform::config_dir(n), "config.json"))
            .collect();
        Self::with_paths(
            gopath::join2(&platform::config_dir(APP_DIR_NAME), "config.json"),
            legacy,
        )
    }

    pub fn with_paths(primary_path: String, legacy_paths: Vec<String>) -> Self {
        Manager {
            primary_path,
            legacy_paths,
        }
    }

    pub fn config_path(&self) -> &str {
        &self.primary_path
    }

    /// Reads the primary file, else the first legacy one (migrating it).
    pub fn load(&self) -> Result<AppConfig, String> {
        let mut paths = vec![self.primary_path.clone()];
        paths.extend(self.legacy_paths.iter().cloned());
        for path in &paths {
            let data = match std::fs::read(path) {
                Ok(d) => d,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(format!(
                        "cannot read {path}: {}",
                        go_io_error("open", path, &e)
                    ))
                }
            };
            let text = String::from_utf8_lossy(&data);
            if text.trim().is_empty() {
                // an empty file (e.g. truncated by an editor) is an empty configuration
                let cfg = AppConfig::default();
                if path != &self.primary_path {
                    let _ = self.save(&cfg);
                }
                return Ok(cfg);
            }
            match decode(&text) {
                Ok(cfg) => {
                    if path != &self.primary_path {
                        let _ = self.save(&cfg);
                    }
                    return Ok(cfg);
                }
                Err(DecodeError::Invalid(msg)) => {
                    return Err(format!(
                        "{path} is not a valid ghox config ({msg}); fix it, or move it aside (e.g. rename it to config.json.bak) to start with an empty configuration"
                    ))
                }
            }
        }
        Ok(AppConfig::default())
    }

    /// Writes atomically with mode 0600 (the file may hold access tokens).
    pub fn save(&self, cfg: &AppConfig) -> Result<(), String> {
        let dir = gopath::dir(&self.primary_path);
        platform::mkdir_all(&dir, 0o700).map_err(|e| go_io_error("mkdir", &dir, &e))?;
        write_atomic(
            &self.primary_path,
            encode(cfg).as_bytes(),
            0o600,
            ".config-",
        )
    }
}

/// Writes `path` through a temporary file in the same directory, then renames it.
pub fn write_atomic(path: &str, data: &[u8], mode: u32, prefix: &str) -> Result<(), String> {
    let dir = gopath::dir(path);
    let mut tmp = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".tmp")
        .tempfile_in(&dir)
        .map_err(|e| go_io_error("open", &dir, &e))?;
    tmp.write_all(data).map_err(|e| e.to_string())?;
    let tmp_path = tmp.path().to_string_lossy().into_owned();
    if let Err(e) = platform::chmod(&tmp_path, mode) {
        if !platform::is_windows() {
            return Err(go_io_error("chmod", &tmp_path, &e));
        }
    }
    tmp.as_file().sync_all().ok();
    // Windows: a virus scanner or indexer can hold the target for a moment
    let mut attempt = 0;
    loop {
        match tmp.persist(path) {
            Ok(_) => return Ok(()),
            Err(e) if platform::is_windows() && attempt < 5 => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(40 * attempt));
                tmp = e.file;
            }
            Err(e) => return Err(go_io_error("rename", path, &e.error)),
        }
    }
}

/// Formats an I/O error the way Go's `*PathError` prints.
pub fn go_io_error(op: &str, path: &str, e: &std::io::Error) -> String {
    let reason = match e.kind() {
        std::io::ErrorKind::NotFound => "no such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::AlreadyExists => "file exists".to_string(),
        _ => {
            let s = e.to_string();
            // "Is a directory (os error 21)" -> "is a directory"
            let s = s.split(" (os error").next().unwrap_or(&s).to_string();
            let mut c = s.chars();
            match c.next() {
                Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
                None => s,
            }
        }
    };
    format!("{op} {path}: {reason}")
}

/// Loads the default configuration.
pub fn load() -> Result<AppConfig, String> {
    Manager::new().load()
}

/// Saves to the default configuration path.
pub fn save(cfg: &AppConfig) -> Result<(), String> {
    Manager::new().save(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_keeps_go_layout() {
        let cfg = AppConfig {
            accounts: vec![Account {
                name: "work".into(),
                git_email: "a<b>@c.d".into(),
                ssh: Some(SshConfig {
                    key_path: "~/.ssh/id".into(),
                    host_alias: String::new(),
                }),
                platform: Some(PlatformConfig {
                    kind: "github".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = encode(&cfg);
        assert_eq!(
            text,
            "{\n  \"accounts\": [\n    {\n      \"name\": \"work\",\n      \"gitEmail\": \"a\\u003cb\\u003e@c.d\",\n      \"ssh\": {\n        \"keyPath\": \"~/.ssh/id\"\n      },\n      \"platform\": {\n        \"type\": \"github\"\n      }\n    }\n  ]\n}\n"
        );
        assert_eq!(decode(&text).unwrap(), cfg);
    }

    #[test]
    fn decode_is_lenient_like_go() {
        let cfg =
            decode(r#"{"Accounts":[{"NAME":"x","gitEmail":null,"extra":1}],"activityLog":null}"#)
                .unwrap();
        assert_eq!(cfg.accounts[0].name, "x");
        assert!(cfg.activity_log.is_empty());
    }

    #[test]
    fn decode_errors_use_go_wording() {
        assert_eq!(
            decode(r#"{"accounts":[{"name":5}]}"#),
            Err(DecodeError::Invalid(
                "json: cannot unmarshal number into Go struct field AppConfig.accounts.0.name of type string".into()
            ))
        );
        assert_eq!(
            decode(r#"{"accounts":{}}"#),
            Err(DecodeError::Invalid(
                "json: cannot unmarshal object into Go struct field AppConfig.accounts of type []config.Account"
                    .into()
            ))
        );
        assert_eq!(
            decode("[]"),
            Err(DecodeError::Invalid(
                "json: cannot unmarshal array into Go value of type config.AppConfig".into()
            ))
        );
        assert_eq!(
            decode("{\"accounts\": ["),
            Err(DecodeError::Invalid("unexpected end of JSON input".into()))
        );
    }

    #[test]
    fn load_migrates_legacy_and_never_clobbers_corrupt_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        std::fs::create_dir_all(dir.path().join("ghe")).unwrap();
        std::fs::write(p("ghe/config.json"), r#"{"accounts":[{"name":"old"}]}"#).unwrap();
        let m = Manager::with_paths(p("ghox/config.json"), vec![p("ghe/config.json")]);
        assert_eq!(m.load().unwrap().accounts[0].name, "old");
        assert!(std::path::Path::new(&p("ghox/config.json")).exists());

        std::fs::write(p("ghox/config.json"), "{oops").unwrap();
        let err = m.load().unwrap_err();
        assert!(err.contains("is not a valid ghox config (invalid character 'o' looking for beginning of object key string)"), "{err}");
        assert_eq!(
            std::fs::read_to_string(p("ghox/config.json")).unwrap(),
            "{oops"
        );

        std::fs::write(p("ghox/config.json"), "  \n").unwrap();
        assert!(m.load().unwrap().accounts.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn save_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("sub/config.json")
            .to_string_lossy()
            .into_owned();
        Manager::with_paths(path.clone(), vec![])
            .save(&AppConfig::default())
            .unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(platform::mode_of(&meta), 0o600);
        assert_eq!(
            platform::mode_of(&std::fs::metadata(dir.path().join("sub")).unwrap()),
            0o700
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\n  \"accounts\": []\n}\n"
        );
    }
}
