//! Port of `internal/update`: self-update from GitHub releases with checksum
//! verification, backup and rollback.

pub mod binary;
pub mod checksum;
pub mod github;
pub mod permissions;
pub mod platform;
pub mod version;

pub use binary::*;
pub use checksum::*;
pub use github::*;
pub use permissions::*;
pub use platform::*;
pub use version::*;

use crate::gopath;
use std::io::Read;

pub const ERR_DOWNLOAD_FAILED: &str = "failed to download update";
pub const ERR_CHECKSUM_MISMATCH: &str = "checksum verification failed - possible security issue";
pub const ERR_PERMISSION_DENIED: &str = "insufficient permissions to update";
pub const ERR_BACKUP_FAILED: &str = "failed to create backup";
pub const ERR_RESTORE_FAILED: &str = "failed to restore from backup";
pub const ERR_NO_BACKUP: &str = "no backup available for rollback";
pub const ERR_INVALID_VERSION: &str = "invalid version format";
pub const ERR_ASSET_NOT_FOUND: &str = "no compatible asset found for this platform";
pub const ERR_NETWORK: &str = "network error while contacting GitHub";
pub const ERR_NO_RELEASES: &str = "no releases found";
pub const ERR_EXTRACT_FAILED: &str = "failed to extract downloaded archive";

pub const DEFAULT_REPO_OWNER: &str = "podsni";
pub const DEFAULT_REPO_NAME: &str = "ghox";
pub const DEFAULT_BINARY_NAME: &str = "ghox";
pub const LEGACY_REPO_OWNER: &str = "dwirx";
pub const LEGACY_REPO_NAME: &str = "ghex";
pub const LEGACY_BINARY_NAME: &str = "ghex";

pub struct Updater {
    pub current_version: String,
    pub repo_owner: String,
    pub repo_name: String,
    pub binary_name: String,
    pub client: GitHubClient,
    pub binary_manager: BinaryManager,
}

impl Updater {
    pub fn new(current_version: &str) -> Result<Self, String> {
        Ok(Updater {
            current_version: current_version.into(),
            repo_owner: DEFAULT_REPO_OWNER.into(),
            repo_name: DEFAULT_REPO_NAME.into(),
            binary_name: DEFAULT_BINARY_NAME.into(),
            client: GitHubClient::default(),
            binary_manager: BinaryManager::new()?,
        })
    }

    /// The latest release, falling back to the legacy repository when ours has none.
    fn latest_release(&self) -> Result<ReleaseInfo, String> {
        let r = self
            .client
            .get_latest_release(&self.repo_owner, &self.repo_name);
        if let Err(e) = &r {
            if e.starts_with(ERR_NO_RELEASES) && self.repo_name != LEGACY_REPO_NAME {
                if let Ok(legacy) = self
                    .client
                    .get_latest_release(LEGACY_REPO_OWNER, LEGACY_REPO_NAME)
                {
                    return Ok(legacy);
                }
            }
        }
        r
    }

    /// (release, has_update). A release that does not parse is still returned in the error case.
    pub fn check_for_update(&self) -> Result<(ReleaseInfo, bool), String> {
        let release = self.latest_release()?;
        let current = parse_version(&self.current_version)
            .map_err(|e| format!("failed to parse current version: {e}"))?;
        let latest = parse_version(&release.tag_name)
            .map_err(|e| format!("failed to parse latest version: {e}"))?;
        let newer = latest.is_newer_than(&current);
        Ok((release, newer))
    }

    pub fn update(
        &self,
        release: &ReleaseInfo,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), String> {
        check_write_permission(&self.binary_manager.binary_path)?;
        let asset = select_asset(release)?;
        let tmp = tempfile::Builder::new()
            .prefix("ghox-update-")
            .tempdir()
            .map_err(|e| format!("failed to create temp directory: {e}"))?;
        let tmp_dir = tmp.path().to_string_lossy().into_owned();
        let archive = gopath::join2(&tmp_dir, &gopath::base(&asset.name));
        self.client.download_asset(asset, &archive, progress)?;
        let sums = self
            .client
            .download_checksums(release)
            .map_err(|e| format!("failed to download checksums: {e}"))?;
        if !sums.is_empty() {
            let entries = parse_checksum_file(&sums);
            let expected = find_checksum(&entries, &asset.name).ok_or_else(|| {
                format!(
                    "{ERR_CHECKSUM_MISMATCH}: no checksum listed for {}",
                    asset.name
                )
            })?;
            verify_checksum(&archive, &expected)?;
        }
        let binary = self.extract_binary(&archive, &tmp_dir)?;
        self.binary_manager.backup()?;
        if let Err(e) = self.binary_manager.replace(&binary) {
            let _ = self.binary_manager.restore();
            return Err(e);
        }
        Ok(())
    }

    fn binary_names(&self) -> [String; 2] {
        let ext = if crate::platform::is_windows() {
            ".exe"
        } else {
            ""
        };
        [
            format!("{}{ext}", self.binary_name),
            format!("{LEGACY_BINARY_NAME}{ext}"),
        ]
    }

    fn is_binary_name(&self, base: &str) -> bool {
        self.binary_names().iter().any(|n| n == base)
    }

    pub fn extract_binary(&self, archive: &str, dest_dir: &str) -> Result<String, String> {
        if archive.ends_with(".zip") {
            self.extract_zip(archive, dest_dir)
        } else {
            self.extract_tar_gz(archive, dest_dir)
        }
    }

    fn extract_tar_gz(&self, archive: &str, dest_dir: &str) -> Result<String, String> {
        let fail = |e: String| format!("{ERR_EXTRACT_FAILED}: {e}");
        let f = std::fs::File::open(archive)
            .map_err(|e| fail(crate::config::go_io_error("open", archive, &e)))?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(f));
        let entries = tar.entries().map_err(|e| fail(e.to_string()))?;
        for entry in entries {
            let mut entry = entry.map_err(|e| fail(e.to_string()))?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let name = entry
                .path()
                .map_err(|e| fail(e.to_string()))?
                .to_string_lossy()
                .into_owned();
            if !self.is_binary_name(&gopath::base(&name)) {
                continue;
            }
            return write_extracted(&mut entry, dest_dir, &self.binary_names()[0]);
        }
        Err(fail("binary not found in archive".into()))
    }

    fn extract_zip(&self, archive: &str, dest_dir: &str) -> Result<String, String> {
        let fail = |e: String| format!("{ERR_EXTRACT_FAILED}: {e}");
        let f = std::fs::File::open(archive)
            .map_err(|e| fail(crate::config::go_io_error("open", archive, &e)))?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| fail(e.to_string()))?;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(|e| fail(e.to_string()))?;
            if file.is_dir() || !self.is_binary_name(&gopath::base(file.name())) {
                continue;
            }
            return write_extracted(&mut file, dest_dir, &self.binary_names()[0]);
        }
        Err(fail("binary not found in archive".into()))
    }

    pub fn rollback(&self) -> Result<(), String> {
        self.binary_manager.restore()
    }

    pub fn has_backup(&self) -> bool {
        self.binary_manager.has_backup()
    }

    /// Releases newer than `from_version`, newest first as the API lists them.
    pub fn get_changelog(&self, from_version: &str) -> Result<Vec<ReleaseInfo>, String> {
        let mut releases = self
            .client
            .get_releases(&self.repo_owner, &self.repo_name, 20);
        let empty = releases.as_ref().map(|r| r.is_empty()).unwrap_or(true);
        if empty && self.repo_name != LEGACY_REPO_NAME {
            if let Ok(legacy) = self
                .client
                .get_releases(LEGACY_REPO_OWNER, LEGACY_REPO_NAME, 20)
            {
                if !legacy.is_empty() {
                    releases = Ok(legacy);
                }
            }
        }
        let releases = releases?;
        let from = parse_version(from_version)?;
        Ok(releases
            .into_iter()
            .filter(|r| parse_version(&r.tag_name).is_ok_and(|v| v.is_newer_than(&from)))
            .collect())
    }
}

fn write_extracted(src: &mut dyn Read, dest_dir: &str, name: &str) -> Result<String, String> {
    let fail = |e: String| format!("{ERR_EXTRACT_FAILED}: {e}");
    let dest = gopath::join2(dest_dir, name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o755);
    }
    let mut out = opts
        .open(&dest)
        .map_err(|e| fail(crate::config::go_io_error("open", &dest, &e)))?;
    std::io::copy(src, &mut out).map_err(|e| fail(e.to_string()))?;
    Ok(dest)
}

pub fn format_changelog(releases: &[ReleaseInfo]) -> String {
    if releases.is_empty() {
        return "No changes found.".into();
    }
    let mut out = String::new();
    for r in releases {
        out.push_str(&format!("\n## {} ({})\n{}\n", r.name, r.tag_name, r.body));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updater(dir: &str) -> Updater {
        Updater {
            current_version: "0.2.0".into(),
            repo_owner: DEFAULT_REPO_OWNER.into(),
            repo_name: DEFAULT_REPO_NAME.into(),
            binary_name: DEFAULT_BINARY_NAME.into(),
            client: GitHubClient {
                base_url: "http://127.0.0.1:1".into(),
            },
            binary_manager: BinaryManager {
                binary_path: format!("{dir}/ghox"),
                backup_path: format!("{dir}/backup"),
            },
        }
    }

    #[test]
    fn extracts_binary_from_tar_gz_and_zip() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        let u = updater(d);
        // tar.gz with a nested ghex binary (legacy name) and a README
        let tgz = format!("{d}/a.tar.gz");
        {
            let f = std::fs::File::create(&tgz).unwrap();
            let mut b = tar::Builder::new(flate2::write::GzEncoder::new(
                f,
                flate2::Compression::default(),
            ));
            let legacy = if crate::platform::is_windows() {
                "dist/ghex.exe"
            } else {
                "dist/ghex"
            };
            for (name, data) in [("README.md", &b"readme"[..]), (legacy, &b"BIN"[..])] {
                let mut h = tar::Header::new_gnu();
                h.set_size(data.len() as u64);
                h.set_mode(0o644);
                h.set_cksum();
                b.append_data(&mut h, name, data).unwrap();
            }
            b.into_inner().unwrap().finish().unwrap();
        }
        let out = format!("{d}/out");
        std::fs::create_dir(&out).unwrap();
        let p = u.extract_binary(&tgz, &out).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"BIN");
        assert!(p.ends_with("/ghox") || p.ends_with("ghox.exe"));
        let zipf = format!("{d}/a.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zipf).unwrap());
            z.start_file::<_, ()>("other.txt", Default::default())
                .unwrap();
            z.finish().unwrap();
        }
        assert_eq!(
            u.extract_binary(&zipf, &out).unwrap_err(),
            "failed to extract downloaded archive: binary not found in archive"
        );
    }

    #[test]
    fn changelog_format() {
        assert_eq!(format_changelog(&[]), "No changes found.");
        let r = ReleaseInfo {
            name: "N".into(),
            tag_name: "v1".into(),
            body: "B".into(),
            ..Default::default()
        };
        assert_eq!(format_changelog(&[r]), "\n## N (v1)\nB\n");
    }

    #[test]
    fn network_errors_are_wrapped() {
        let dir = tempfile::tempdir().unwrap();
        let u = updater(dir.path().to_str().unwrap());
        let e = u.check_for_update().unwrap_err();
        assert!(e.starts_with("network error while contacting GitHub: Get \"http://127.0.0.1:1/repos/podsni/ghox/releases/latest\""), "{e}");
    }
}
