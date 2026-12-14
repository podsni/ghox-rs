//! Port of `internal/uninstall`: remove the binary, and optionally the configuration.

use crate::config::{APP_DIR_NAME, LEGACY_DIR_NAMES};
use crate::{gopath, platform};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub force: bool,
    pub purge: bool,
    pub keep_config: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub binary_path: String,
    pub config_path: String,
    pub legacy_config: String,
    /// Windows only.
    pub path_entry: String,
    pub files_to_remove: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallResult {
    pub success: bool,
    pub binary_removed: bool,
    pub config_removed: bool,
    pub path_updated: bool,
    pub removed_files: Vec<String>,
    pub errors: Vec<String>,
}

const BINARY_NAME: &str = "ghox";

pub struct Service {
    pub binary_path: String,
    pub config_path: String,
    pub legacy_configs: Vec<String>,
    /// Data directories removed together with the config (update backups).
    pub extra_dirs: Vec<String>,
    pub install_dir: String,
}

/// The running executable when it is called ghox (not a test binary or a renamed copy).
fn running_binary_path() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return String::new();
    };
    let exe = platform::resolve_symlinks(&exe)
        .unwrap_or_else(|_| platform::strip_verbatim(&exe.to_string_lossy()));
    let base = gopath::base(&exe);
    if base.strip_suffix(".exe").unwrap_or(&base) != BINARY_NAME {
        return String::new();
    }
    exe
}

impl Default for Service {
    fn default() -> Self {
        Self::new()
    }
}

impl Service {
    pub fn new() -> Self {
        let mut s = Service {
            binary_path: String::new(),
            config_path: platform::config_dir(APP_DIR_NAME),
            legacy_configs: LEGACY_DIR_NAMES
                .iter()
                .map(|n| platform::config_dir(n))
                .collect(),
            extra_dirs: vec![gopath::join2(&platform::home_dir(), ".ghox")],
            install_dir: String::new(),
        };
        if platform::is_windows() {
            let mut local = std::env::var("LOCALAPPDATA").unwrap_or_default();
            if local.is_empty() {
                local = gopath::join(&[platform::home_dir().as_str(), "AppData", "Local"]);
            }
            s.install_dir = gopath::join2(&local, BINARY_NAME);
            s.binary_path = gopath::join2(&s.install_dir, &format!("{BINARY_NAME}.exe"));
            s.extra_dirs = vec![gopath::join2(&platform::config_dir(BINARY_NAME), "backup")];
        } else {
            s.install_dir = "/usr/local/bin".into();
            s.binary_path = gopath::join2(&s.install_dir, BINARY_NAME);
        }
        let running = running_binary_path();
        if !running.is_empty() {
            s.install_dir = gopath::dir(&running);
            s.binary_path = running;
        }
        s
    }

    pub fn preview(&self) -> Preview {
        let mut p = Preview {
            binary_path: self.binary_path.clone(),
            config_path: self.config_path.clone(),
            ..Default::default()
        };
        if platform::file_exists(&self.binary_path) {
            p.files_to_remove.push(self.binary_path.clone());
        }
        if platform::file_exists(&self.config_path) {
            p.files_to_remove.push(self.config_path.clone());
        }
        for l in &self.legacy_configs {
            if platform::file_exists(l) {
                if p.legacy_config.is_empty() {
                    p.legacy_config = l.clone();
                }
                p.files_to_remove.push(l.clone());
            }
        }
        for d in &self.extra_dirs {
            if platform::file_exists(d) {
                p.files_to_remove.push(d.clone());
            }
        }
        // an exact entry, not a prefix (`C:\bin` must not match `C:\bin2`)
        if platform::is_windows()
            && remove_path_entry(
                &std::env::var("PATH").unwrap_or_default(),
                &self.install_dir,
            )
            .1
        {
            p.path_entry = self.install_dir.clone();
        }
        p
    }

    pub fn execute(&self, opts: Options) -> UninstallResult {
        let mut r = UninstallResult {
            success: true,
            ..Default::default()
        };
        if opts.dry_run {
            r.removed_files = self.preview().files_to_remove;
            return r;
        }
        if platform::file_exists(&self.binary_path) {
            match self.remove_binary() {
                Ok(()) => {
                    r.binary_removed = true;
                    r.removed_files.push(self.binary_path.clone());
                }
                Err(e) => {
                    r.errors.push(format!("Failed to remove binary: {e}"));
                    r.success = false;
                }
            }
        }
        if opts.purge {
            let existing: Vec<String> = self
                .config_dirs()
                .into_iter()
                .filter(|p| platform::file_exists(p))
                .collect();
            match self.remove_config() {
                Ok(()) => {
                    r.config_removed = true;
                    r.removed_files.extend(existing);
                }
                Err(e) => r.errors.push(format!("Failed to remove config: {e}")),
            }
        }
        if platform::is_windows() {
            if let Err(e) = self.remove_from_path() {
                r.errors.push(format!("Failed to update PATH: {e}"));
            }
        }
        r
    }

    pub fn remove_binary(&self) -> Result<(), String> {
        if !platform::file_exists(&self.binary_path) {
            return Ok(());
        }
        remove_executable(&self.binary_path, &self.install_dir).map_err(|e| {
            format!(
                "cannot remove {}: {e} (try running with elevated privileges)",
                self.binary_path
            )
        })?;
        if platform::is_windows() && !self.install_dir.is_empty() {
            if let Ok(mut entries) = std::fs::read_dir(&self.install_dir) {
                if entries.next().is_none() {
                    let _ = std::fs::remove_dir(&self.install_dir);
                }
            }
        }
        Ok(())
    }

    fn config_dirs(&self) -> Vec<String> {
        let mut d = vec![self.config_path.clone()];
        d.extend(self.legacy_configs.iter().cloned());
        d.extend(self.extra_dirs.iter().cloned());
        d
    }

    pub fn remove_config(&self) -> Result<(), String> {
        let mut last = Ok(());
        for d in self.config_dirs() {
            if platform::file_exists(&d) {
                let res = if platform::is_dir(&d) {
                    std::fs::remove_dir_all(&d)
                } else {
                    std::fs::remove_file(&d)
                };
                if let Err(e) = res {
                    last = Err(crate::config::go_io_error("unlinkat", &d, &e));
                }
            }
        }
        last
    }

    pub fn remove_from_path(&self) -> Result<(), String> {
        if !platform::is_windows() || self.install_dir.is_empty() {
            return Ok(());
        }
        remove_from_user_path(&self.install_dir)
            .map(|_| ())
            .map_err(|e| {
                format!(
                    "remove {} from your PATH manually: {e}",
                    crate::gojson::go_quote(&self.install_dir)
                )
            })
    }

    pub fn binary_exists(&self) -> bool {
        platform::file_exists(&self.binary_path)
    }

    pub fn config_exists(&self) -> bool {
        self.config_dirs().iter().any(|d| platform::file_exists(d))
    }

    pub fn manual_removal_instructions(&self) -> String {
        if platform::is_windows() {
            return format!(
                "Manual removal instructions:\n1. Delete: {}\n2. Remove '{}' from your PATH environment variable\n3. Optionally delete config: {}",
                self.binary_path, self.install_dir, self.config_path
            );
        }
        format!(
            "Manual removal instructions:\n  sudo rm {}\n  rm -rf {}",
            self.binary_path, self.config_path
        )
    }
}

/// Removes `dir` from a ';'-separated PATH value (case-insensitive, quotes and
/// trailing separators ignored).
pub fn remove_path_entry(path_list: &str, dir: &str) -> (String, bool) {
    let normalize = |p: &str| {
        p.trim()
            .trim_matches('"')
            .trim()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    let target = normalize(dir);
    let mut changed = false;
    let kept: Vec<&str> = path_list
        .split(';')
        .filter(|e| {
            let drop = !target.is_empty() && normalize(e) == target;
            changed |= drop;
            !drop
        })
        .collect();
    (kept.join(";"), changed)
}

#[cfg(not(windows))]
fn remove_executable(path: &str, _install_dir: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(crate::config::go_io_error("remove", path, &e)),
    }
}

#[cfg(not(windows))]
fn remove_from_user_path(_dir: &str) -> Result<bool, String> {
    Ok(false)
}

/// A running .exe cannot be deleted: move it aside and let a detached cmd.exe
/// delete it once this process has exited.
#[cfg(windows)]
fn remove_executable(path: &str, install_dir: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let err = match std::fs::remove_file(path) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => crate::config::go_io_error("remove", path, &e),
    };
    // current_exe() keeps whatever spelling the process was started with (8.3 names such as
    // RUNNER~1, other case), so compare the resolved forms of both paths
    let resolved = |p: &std::path::Path| {
        platform::resolve_symlinks(p)
            .unwrap_or_else(|_| platform::strip_verbatim(&p.to_string_lossy()))
    };
    let me = std::env::current_exe()
        .map(|p| resolved(&p))
        .unwrap_or_default();
    let target = resolved(std::path::Path::new(path));
    if me.is_empty() || !gopath::clean(&me).eq_ignore_ascii_case(&gopath::clean(&target)) {
        return Err(err);
    }
    let pending = format!("{path}.uninstall");
    let _ = std::fs::remove_file(&pending);
    if let Err(re) = std::fs::rename(path, &pending) {
        return Err(format!("{err} (rename: {re})"));
    }
    let mut script = format!("/C ping -n 3 127.0.0.1 >NUL & del /F /Q \"{pending}\"");
    if !install_dir.is_empty() {
        script.push_str(&format!(" & rmdir \"{install_dir}\" 2>NUL"));
    }
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd.exe")
        .raw_arg(&script)
        .creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("binary moved to {pending} but could not schedule its deletion: {e}"))
}

#[cfg(windows)]
fn remove_from_user_path(dir: &str) -> Result<bool, String> {
    use winreg::enums::{RegType, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};
    use winreg::{RegKey, RegValue};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_QUERY_VALUE | KEY_SET_VALUE)
        .map_err(|e| e.to_string())?;
    let raw = match key.get_raw_value("Path") {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let current: String = key.get_value("Path").map_err(|e| e.to_string())?;
    let (updated, changed) = remove_path_entry(&current, dir);
    if !changed {
        return Ok(false);
    }
    if raw.vtype == RegType::REG_EXPAND_SZ {
        let mut bytes: Vec<u8> = updated
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        bytes.shrink_to_fit();
        key.set_raw_value(
            "Path",
            &RegValue {
                vtype: RegType::REG_EXPAND_SZ,
                bytes,
            },
        )
        .map_err(|e| e.to_string())?;
    } else {
        key.set_value("Path", &updated).map_err(|e| e.to_string())?;
    }
    // WM_SETTINGCHANGE without unsafe FFI: .NET broadcasts it on any user-scope change.
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::SetEnvironmentVariable('GHOX_PATH_REFRESH', $null, 'User')",
        ])
        .output();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_entry_must_match_exactly() {
        let (out, changed) = remove_path_entry(r"C:\bin2;C:\binary", r"C:\bin");
        assert!(!changed);
        assert_eq!(out, r"C:\bin2;C:\binary");
    }

    #[test]
    fn path_entry_removal() {
        let (out, changed) = remove_path_entry(
            r#"C:\Windows;"C:\Users\a\AppData\Local\ghox\";D:\x"#,
            r"c:\users\a\appdata\local\GHOX",
        );
        assert!(changed);
        assert_eq!(out, r"C:\Windows;D:\x");
        assert_eq!(remove_path_entry("a;b", ""), ("a;b".to_string(), false));
    }

    #[test]
    fn dry_run_and_purge() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        let bin = format!("{d}/bin/ghox");
        std::fs::create_dir_all(format!("{d}/bin")).unwrap();
        std::fs::write(&bin, b"x").unwrap();
        std::fs::create_dir_all(format!("{d}/cfg/ghox")).unwrap();
        std::fs::create_dir_all(format!("{d}/cfg/ghe")).unwrap();
        let s = Service {
            binary_path: bin.clone(),
            config_path: format!("{d}/cfg/ghox"),
            legacy_configs: vec![format!("{d}/cfg/ghe"), format!("{d}/cfg/github-switch")],
            extra_dirs: vec![format!("{d}/.ghox")],
            install_dir: format!("{d}/bin"),
        };
        let p = s.preview();
        assert_eq!(p.files_to_remove.len(), 3);
        assert_eq!(p.legacy_config, format!("{d}/cfg/ghe"));
        let r = s.execute(Options {
            dry_run: true,
            ..Default::default()
        });
        assert_eq!(r.removed_files.len(), 3);
        assert!(s.binary_exists());
        let r = s.execute(Options {
            purge: true,
            ..Default::default()
        });
        assert!(r.success && r.binary_removed && r.config_removed);
        assert!(!s.binary_exists() && !s.config_exists());
    }
}
