//! Port of `internal/update/permissions.go`: can we replace the binary?

use super::binary::{check_write_permission, get_current_binary_path};
use crate::{gopath, platform};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionError {
    pub path: String,
    pub needs_sudo: bool,
    pub instruction: String,
}

/// `Ok(Some(..))` when the binary's directory is not writable.
pub fn check_update_permissions() -> Result<Option<PermissionError>, String> {
    let binary = get_current_binary_path()?;
    if check_write_permission(&binary).is_err() {
        return Ok(Some(create_permission_error(&binary)));
    }
    Ok(None)
}

pub fn create_permission_error(binary: &str) -> PermissionError {
    let dir = gopath::dir(binary);
    if platform::is_windows() {
        return PermissionError {
            path: binary.into(),
            needs_sudo: false,
            instruction: format!(
                "Cannot write to {dir}\n\nPlease try one of the following:\n1. Run the command prompt as Administrator\n2. Move ghox to a user-writable location\n3. Manually download the update from GitHub releases"
            ),
        };
    }
    if is_system_path(&dir) {
        return PermissionError {
            path: binary.into(),
            needs_sudo: true,
            instruction: format!(
                "Cannot write to {dir} (requires elevated permissions)\n\nPlease try one of the following:\n1. Run with sudo: sudo ghox update\n2. Move ghox to a user-writable location (e.g., ~/.local/bin)\n3. Manually download the update from GitHub releases"
            ),
        };
    }
    PermissionError {
        path: binary.into(),
        needs_sudo: false,
        instruction: format!("Cannot write to {dir}\n\nPlease check the directory permissions or try:\nchmod u+w {dir}"),
    }
}

pub fn is_system_path(path: &str) -> bool {
    ["/usr/local/bin", "/usr/bin", "/bin", "/opt", "/usr/local"]
        .iter()
        .any(|sp| path == *sp || path.starts_with(&format!("{sp}/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_paths_need_sudo() {
        assert!(is_system_path("/usr/local/bin"));
        assert!(is_system_path("/opt/x"));
        assert!(!is_system_path("/optional"));
        if !platform::is_windows() {
            assert!(create_permission_error("/usr/bin/ghox").needs_sudo);
            assert!(create_permission_error("/home/u/bin/ghox")
                .instruction
                .ends_with("chmod u+w /home/u/bin"));
        }
    }
}
