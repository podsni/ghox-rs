//! Port of `internal/update/binary.go`: backup, replace and restore the executable.

use super::{ERR_BACKUP_FAILED, ERR_NO_BACKUP, ERR_PERMISSION_DENIED, ERR_RESTORE_FAILED};
use crate::config::go_io_error;
use crate::{gopath, platform};

pub struct BinaryManager {
    pub binary_path: String,
    pub backup_path: String,
}

/// The running executable with symlinks resolved.
pub fn get_current_binary_path() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("failed to get executable path: {e}"))?;
    platform::resolve_symlinks(&exe).map_err(|e| format!("failed to resolve symlinks: {e}"))
}

pub fn get_backup_path() -> String {
    if platform::is_windows() {
        let mut base = std::env::var("APPDATA").unwrap_or_default();
        if base.is_empty() {
            base = gopath::join(&[
                std::env::var("USERPROFILE").unwrap_or_default().as_str(),
                "AppData",
                "Roaming",
            ]);
        }
        return gopath::join(&[base.as_str(), "ghox", "backup", "ghox.exe.backup"]);
    }
    let mut home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        home = platform::temp_dir();
    }
    gopath::join(&[home.as_str(), ".ghox", "backup", "ghox.backup"])
}

/// Copies with the source's permission bits, like the Go `copyFile`.
pub fn copy_file(src: &str, dst: &str) -> Result<(), String> {
    let mut input = std::fs::File::open(src).map_err(|e| go_io_error("open", src, &e))?;
    let meta = input.metadata().map_err(|e| go_io_error("stat", src, &e))?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(platform::mode_of(&meta) & 0o777);
    }
    #[cfg(not(unix))]
    let _ = &meta;
    let mut out = opts.open(dst).map_err(|e| go_io_error("open", dst, &e))?;
    std::io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_executable(path: &str) -> Result<(), String> {
    if platform::is_windows() {
        return Ok(());
    }
    platform::chmod(path, 0o755).map_err(|e| go_io_error("chmod", path, &e))
}

/// Creates and removes a probe file next to `path`.
pub fn check_write_permission(path: &str) -> Result<(), String> {
    let dir = gopath::dir(path);
    let probe = gopath::join2(&dir, ".ghox_permission_check");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(_) => Err(format!("{ERR_PERMISSION_DENIED}: cannot write to {dir}")),
    }
}

/// Windows cannot delete a running executable; a replaced one is removed on next start.
pub fn cleanup_old_binary() {
    if !platform::is_windows() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(format!("{}.old", exe.to_string_lossy()));
    }
}

fn rename(from: &str, to: &str) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|e| {
        let g = go_io_error("rename", from, &e);
        // Go's LinkError: "rename OLD NEW: reason"
        g.replacen(
            &format!("rename {from}:"),
            &format!("rename {from} {to}:"),
            1,
        )
    })
}

impl BinaryManager {
    pub fn new() -> Result<Self, String> {
        Ok(BinaryManager {
            binary_path: get_current_binary_path()?,
            backup_path: get_backup_path(),
        })
    }

    pub fn backup(&self) -> Result<(), String> {
        let dir = gopath::dir(&self.backup_path);
        platform::mkdir_all(&dir, 0o755)
            .map_err(|e| format!("{ERR_BACKUP_FAILED}: {}", go_io_error("mkdir", &dir, &e)))?;
        copy_file(&self.binary_path, &self.backup_path)
            .map_err(|e| format!("{ERR_BACKUP_FAILED}: {e}"))
    }

    pub fn has_backup(&self) -> bool {
        std::fs::metadata(&self.backup_path).is_ok()
    }

    pub fn restore(&self) -> Result<(), String> {
        if !self.has_backup() {
            return Err(ERR_NO_BACKUP.into());
        }
        self.replace(&self.backup_path)
            .map_err(|e| format!("{ERR_RESTORE_FAILED}: {e}"))
    }

    pub fn replace(&self, new_binary: &str) -> Result<(), String> {
        if platform::is_windows() {
            self.replace_windows(new_binary)
        } else {
            self.replace_unix(new_binary)
        }
    }

    fn replace_unix(&self, new_binary: &str) -> Result<(), String> {
        let tmp = format!("{}.new", self.binary_path);
        let _ = std::fs::remove_file(&tmp);
        let fail = |msg: String| {
            let _ = std::fs::remove_file(&tmp);
            msg
        };
        copy_file(new_binary, &tmp)
            .map_err(|e| fail(format!("failed to stage new binary: {e}")))?;
        set_executable(&tmp).map_err(|e| fail(format!("failed to set permissions: {e}")))?;
        rename(&tmp, &self.binary_path).map_err(|e| fail(format!("failed to replace binary: {e}")))
    }

    fn replace_windows(&self, new_binary: &str) -> Result<(), String> {
        let new_path = format!("{}.new", self.binary_path);
        let old_path = format!("{}.old", self.binary_path);
        let _ = std::fs::remove_file(&new_path);
        if let Err(e) = copy_file(new_binary, &new_path) {
            let _ = std::fs::remove_file(&new_path);
            return Err(format!("failed to stage new binary: {e}"));
        }
        let _ = std::fs::remove_file(&old_path);
        if let Err(e) = rename(&self.binary_path, &old_path) {
            let _ = std::fs::remove_file(&new_path);
            return Err(format!("failed to move current binary aside: {e}"));
        }
        if let Err(e) = rename(&new_path, &self.binary_path) {
            let _ = std::fs::rename(&old_path, &self.binary_path);
            let _ = std::fs::remove_file(&new_path);
            return Err(format!("failed to install new binary: {e}"));
        }
        let _ = std::fs::remove_file(&old_path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows: `fs::canonicalize` yields `\\?\C:\...`, which Go-style path helpers
    /// used to mangle, so the update could not even probe the install directory.
    #[test]
    fn running_binary_path_is_an_ordinary_usable_path() {
        let p = get_current_binary_path().unwrap();
        assert!(!p.starts_with(r"\\?\"), "{p}");
        assert!(platform::file_exists(&p), "{p}");
        let dir = gopath::dir(&p);
        assert!(platform::is_dir(&dir), "dir of {p} is {dir}");
        check_write_permission(&p).unwrap();
    }

    #[test]
    fn backup_replace_restore() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        let bin = format!("{d}/ghox");
        std::fs::write(&bin, b"old").unwrap();
        let newer = format!("{d}/new");
        std::fs::write(&newer, b"new").unwrap();
        let m = BinaryManager {
            binary_path: bin.clone(),
            backup_path: format!("{d}/b/ghox.backup"),
        };
        assert_eq!(m.restore().unwrap_err(), "no backup available for rollback");
        m.backup().unwrap();
        m.replace(&newer).unwrap();
        assert_eq!(std::fs::read(&bin).unwrap(), b"new");
        assert!(!platform::file_exists(&format!("{bin}.new")));
        m.restore().unwrap();
        assert_eq!(std::fs::read(&bin).unwrap(), b"old");
        check_write_permission(&bin).unwrap();
    }
}
