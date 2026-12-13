//! Port of `internal/update/platform.go`: release asset names.

use super::{Asset, ReleaseInfo, DEFAULT_BINARY_NAME, ERR_ASSET_NOT_FOUND, LEGACY_BINARY_NAME};
use crate::platform::{goarch, goos};

pub const SUPPORTED_PLATFORMS: [(&str, &str); 6] = [
    ("linux", "amd64"),
    ("linux", "arm64"),
    ("darwin", "amd64"),
    ("darwin", "arm64"),
    ("windows", "amd64"),
    ("windows", "arm64"),
];

pub fn get_archive_extension(os: &str) -> &'static str {
    if os == "windows" {
        ".zip"
    } else {
        ".tar.gz"
    }
}

pub fn get_asset_name(os: &str, arch: &str) -> String {
    format!("ghox-{os}-{arch}{}", get_archive_extension(os))
}

pub fn get_current_asset_name() -> String {
    get_asset_name(goos(), goarch())
}

pub fn select_asset(release: &ReleaseInfo) -> Result<&Asset, String> {
    select_asset_for_platform(release, goos(), goarch())
}

pub fn select_asset_for_platform<'a>(
    release: &'a ReleaseInfo,
    os: &str,
    arch: &str,
) -> Result<&'a Asset, String> {
    let expected = get_asset_name(os, arch);
    if let Some(a) = release.assets.iter().find(|a| a.name == expected) {
        return Ok(a);
    }
    let ext = get_archive_extension(os);
    for name in [DEFAULT_BINARY_NAME, LEGACY_BINARY_NAME] {
        for alt in [format!("{name}_{os}_{arch}"), format!("{name}-{os}-{arch}")] {
            if let Some(a) = release
                .assets
                .iter()
                .find(|a| a.name.starts_with(&alt) && a.name.ends_with(ext))
            {
                return Ok(a);
            }
        }
    }
    Err(format!("{ERR_ASSET_NOT_FOUND}: {os}/{arch}"))
}

pub fn is_supported_platform(os: &str, arch: &str) -> bool {
    SUPPORTED_PLATFORMS
        .iter()
        .any(|(o, a)| *o == os && *a == arch)
}

pub fn get_platform_display_name(os: &str, arch: &str) -> String {
    let os_name = match os {
        "darwin" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        o => o,
    };
    let arch_name = match arch {
        "amd64" => "x64",
        "arm64" => "ARM64",
        a => a,
    };
    format!("{os_name} {arch_name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(names: &[&str]) -> ReleaseInfo {
        ReleaseInfo {
            assets: names
                .iter()
                .map(|n| Asset {
                    name: n.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn selects_exact_then_legacy() {
        let r = rel(&["ghex_linux_amd64_v1.tar.gz", "ghox-linux-amd64.tar.gz"]);
        assert_eq!(
            select_asset_for_platform(&r, "linux", "amd64")
                .unwrap()
                .name,
            "ghox-linux-amd64.tar.gz"
        );
        let r = rel(&["ghex_windows_arm64.zip"]);
        assert_eq!(
            select_asset_for_platform(&r, "windows", "arm64")
                .unwrap()
                .name,
            "ghex_windows_arm64.zip"
        );
        assert_eq!(
            select_asset_for_platform(&r, "darwin", "arm64").unwrap_err(),
            "no compatible asset found for this platform: darwin/arm64"
        );
        assert_eq!(get_platform_display_name("darwin", "arm64"), "macOS ARM64");
    }
}
