//! Port of `internal/git/clone.go`.

use super::{normalize_url, parse_repo_from_url, set_local_identity};
use crate::{gopath, shell};

/// Clones a repository; returns the directory it was cloned into.
pub fn clone(repo_url: &str, target_dir: &str) -> Result<String, String> {
    let (normalized, _) = normalize_url(repo_url).map_err(|e| format!("invalid git URL: {e}"))?;
    let mut args = vec!["clone", "--", normalized.as_str()];
    if !target_dir.is_empty() {
        args.push(target_dir);
    }
    shell::run("git", &args).map_err(|e| format!("failed to clone repository: {e}"))?;
    if !target_dir.is_empty() {
        return Ok(target_dir.to_string());
    }
    let (_, repo) = parse_repo_from_url(&normalized)?;
    Ok(repo.strip_suffix(".git").unwrap_or(&repo).to_string())
}

/// Clones and sets the local identity.
pub fn clone_with_identity(
    repo_url: &str,
    target_dir: &str,
    user_name: &str,
    email: &str,
) -> Result<String, String> {
    let dir = clone(repo_url, target_dir)?;
    if !user_name.is_empty() || !email.is_empty() {
        if let Err(e) = set_local_identity(user_name, email, &dir) {
            println!("Warning: failed to set git identity: {e}");
        }
    }
    Ok(dir)
}

pub fn clone_to_path(repo_url: &str, base_path: &str, target_name: &str) -> Result<String, String> {
    let target = if !target_name.is_empty() {
        gopath::join2(base_path, target_name)
    } else {
        let (normalized, _) =
            normalize_url(repo_url).map_err(|e| format!("invalid git URL: {e}"))?;
        let (_, repo) = parse_repo_from_url(&normalized)?;
        gopath::join2(base_path, repo.strip_suffix(".git").unwrap_or(&repo))
    };
    clone(repo_url, &target)
}
