//! Helpers for the end-to-end tests: isolated homes, running the binary and a
//! tiny HTTP server for downloads and update releases.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub const BIN: &str = env!("CARGO_BIN_EXE_ghox");

#[derive(Debug)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    pub fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// A throw-away HOME with a `repo` working directory.
pub struct Sandbox {
    pub dir: tempfile::TempDir,
    pub env: Vec<(String, String)>,
}

impl Sandbox {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("repo")).unwrap();
        Sandbox {
            dir,
            env: Vec::new(),
        }
    }
    pub fn home(&self) -> &Path {
        self.dir.path()
    }
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }
    pub fn repo(&self) -> PathBuf {
        self.path("repo")
    }
    pub fn set_env(&mut self, k: &str, v: &str) {
        self.env.push((k.into(), v.into()));
    }
    pub fn write(&self, rel: &str, contents: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, contents).unwrap();
    }
    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel)).unwrap_or_default()
    }

    fn command(&self, bin: &str, cwd: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(bin);
        c.args(args)
            .current_dir(cwd)
            .env("HOME", self.home())
            // Windows: the home directory is USERPROFILE, settings live in APPDATA,
            // and git looks at USERPROFILE/HOMEDRIVE+HOMEPATH for the global config.
            .env("USERPROFILE", self.home())
            .env("APPDATA", self.path(".config"))
            .env("LOCALAPPDATA", self.path("AppData/Local"))
            .env_remove("HOMEDRIVE")
            .env_remove("HOMEPATH")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("CLICOLOR")
            .env_remove("NO_COLOR")
            .env_remove("GHOX_GITHUB_API")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .env("TZ", "UTC");
        for (k, v) in &self.env {
            c.env(k, v);
        }
        c
    }

    /// Runs `bin` in `cwd` with `stdin` (never a terminal).
    pub fn run_bin(&self, bin: &str, cwd: &Path, args: &[&str], stdin: &str) -> Out {
        let mut child = self
            .command(bin, cwd, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn");
        let mut sin = child.stdin.take().unwrap();
        let input = stdin.to_string();
        let writer = std::thread::spawn(move || {
            let _ = sin.write_all(input.as_bytes());
        });
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap();
        Out {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    pub fn ghox_in(&self, cwd: &Path, args: &[&str], stdin: &str) -> Out {
        self.run_bin(BIN, cwd, args, stdin)
    }

    /// `ghox args` in the sandbox repo directory.
    pub fn ghox(&self, args: &[&str]) -> Out {
        self.ghox_in(&self.repo(), args, "")
    }

    pub fn ghox_stdin(&self, args: &[&str], stdin: &str) -> Out {
        self.ghox_in(&self.repo(), args, stdin)
    }

    /// Runs git in `cwd` with the sandbox environment; returns trimmed stdout.
    pub fn git_in(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.command("git", cwd, args).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    pub fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.repo(), args)
    }

    /// A repo with one commit and `origin` set to `remote`.
    pub fn init_repo(&self, remote: &str) {
        self.git(&["init", "-q", "-b", "main", "."]);
        self.git(&["config", "user.name", "Work User"]);
        self.git(&["config", "user.email", "work@corp.com"]);
        self.git(&["remote", "add", "origin", remote]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    }

    /// Three accounts: work (ssh+token), Personal (token), lab (self-hosted
    /// GitLab on an unreachable port, missing key).
    pub fn accounts_fixture(&self) {
        std::fs::create_dir_all(self.path(".ssh")).unwrap();
        let st = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "work", "-f"])
            .arg(self.path(".ssh/id_work"))
            .status()
            .unwrap();
        assert!(st.success());
        self.write(
            ".config/ghox/config.json",
            r#"{
  "accounts": [
    {"name":"work","gitUserName":"Work User","gitEmail":"work@corp.com","ssh":{"keyPath":"~/.ssh/id_work","hostAlias":"github-work"},"token":{"username":"workuser","token":"tok123"}},
    {"name":"Personal","gitUserName":"Me","gitEmail":"me@home.com","token":{"username":"meuser","token":"tok456"}},
    {"name":"lab","gitEmail":"lab@x.org","platform":{"type":"gitlab","domain":"127.0.0.1:1"},"token":{"username":"labu","token":"t"},"ssh":{"keyPath":"~/.ssh/missing_key"}}
  ]
}"#,
        );
    }

    pub fn config(&self) -> serde_json::Value {
        serde_json::from_str(&self.read(".config/ghox/config.json")).unwrap()
    }
}

#[cfg(unix)]
pub fn mode(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

// ---- HTTP server ---------------------------------------------------------------

#[derive(Clone)]
pub struct Route {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Route {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Route {
            status: 200,
            headers: vec![],
            body: body.into(),
        }
    }
    pub fn status(status: u16) -> Self {
        Route {
            status,
            headers: vec![],
            body: b"nope".to_vec(),
        }
    }
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
    pub fn redirect(to: &str) -> Self {
        Route::status(302).header("Location", to)
    }
}

pub struct Server {
    pub base: String,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    pub hits: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Arc<Mutex<HashMap<String, Route>>> = Arc::default();
        let hits: Arc<Mutex<Vec<String>>> = Arc::default();
        let (r, h) = (routes.clone(), hits.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let (r, h) = (r.clone(), h.clone());
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf).to_string();
                    let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    h.lock().unwrap().push(target.clone());
                    let path_only = target.split('?').next().unwrap_or("").to_string();
                    let route = {
                        let routes = r.lock().unwrap();
                        routes
                            .get(&target)
                            .or_else(|| routes.get(&path_only))
                            .cloned()
                    }
                    .unwrap_or_else(|| Route::status(404));
                    let mut resp = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                        route.status,
                        route.body.len()
                    );
                    for (k, v) in &route.headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    let _ = s.write_all(resp.as_bytes());
                    let _ = s.write_all(&route.body);
                });
            }
        });
        Server { base, routes, hits }
    }

    pub fn route(&self, path: &str, route: Route) {
        self.routes.lock().unwrap().insert(path.into(), route);
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// Go reference binary for differential tests (`GHOX_GO_BIN`), when available.
pub fn go_bin() -> Option<String> {
    std::env::var("GHOX_GO_BIN")
        .ok()
        .filter(|p| Path::new(p).exists())
}
