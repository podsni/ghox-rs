//! Port of `internal/account/platform.go`: platform names and icons.

pub const PLATFORM_GITHUB: &str = "github";
pub const PLATFORM_GITLAB: &str = "gitlab";
pub const PLATFORM_BITBUCKET: &str = "bitbucket";
pub const PLATFORM_GITEA: &str = "gitea";
pub const PLATFORM_CODEBERG: &str = "codeberg";
pub const PLATFORM_OTHER: &str = "other";

pub const ICON_GITHUB: &str = "🐙";
pub const ICON_GITLAB: &str = "🦊";
pub const ICON_BITBUCKET: &str = "🪣";
pub const ICON_GITEA: &str = "🍵";
pub const ICON_CODEBERG: &str = "🏔️";
pub const ICON_OTHER: &str = "🔗";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformInfo {
    pub kind: &'static str,
    pub icon: &'static str,
    pub name: &'static str,
    pub domain: &'static str,
}

const REGISTRY: [PlatformInfo; 6] = [
    PlatformInfo {
        kind: PLATFORM_GITHUB,
        icon: ICON_GITHUB,
        name: "GitHub",
        domain: "github.com",
    },
    PlatformInfo {
        kind: PLATFORM_GITLAB,
        icon: ICON_GITLAB,
        name: "GitLab",
        domain: "gitlab.com",
    },
    PlatformInfo {
        kind: PLATFORM_BITBUCKET,
        icon: ICON_BITBUCKET,
        name: "Bitbucket",
        domain: "bitbucket.org",
    },
    PlatformInfo {
        kind: PLATFORM_GITEA,
        icon: ICON_GITEA,
        name: "Gitea",
        domain: "",
    },
    PlatformInfo {
        kind: PLATFORM_CODEBERG,
        icon: ICON_CODEBERG,
        name: "Codeberg",
        domain: "codeberg.org",
    },
    PlatformInfo {
        kind: PLATFORM_OTHER,
        icon: ICON_OTHER,
        name: "Other",
        domain: "",
    },
];

/// Display info for a platform type (unknown types are "Other").
pub fn get_platform_info(kind: &str) -> PlatformInfo {
    let k = kind.to_lowercase();
    REGISTRY
        .iter()
        .find(|p| p.kind == k)
        .copied()
        .unwrap_or(REGISTRY[5])
}

pub fn get_platform_icon(kind: &str) -> &'static str {
    get_platform_info(kind).icon
}

pub fn get_platform_name(kind: &str) -> &'static str {
    get_platform_info(kind).name
}

/// "🐙 GitHub", or the icon with the custom domain.
pub fn get_platform_display(kind: &str, custom_domain: &str) -> String {
    let info = get_platform_info(kind);
    if !custom_domain.is_empty() {
        return format!("{} {custom_domain}", info.icon);
    }
    format!("{} {}", info.icon, info.name)
}

pub fn detect_platform_from_url(url: &str) -> &'static str {
    let u = url.to_lowercase();
    if u.contains("github.com") || u.contains("github:") {
        PLATFORM_GITHUB
    } else if u.contains("gitlab.com") || u.contains("gitlab:") {
        PLATFORM_GITLAB
    } else if u.contains("bitbucket.org") || u.contains("bitbucket:") {
        PLATFORM_BITBUCKET
    } else if u.contains("codeberg.org") {
        PLATFORM_CODEBERG
    } else if u.contains("gitea") {
        PLATFORM_GITEA
    } else {
        PLATFORM_OTHER
    }
}

pub fn supported_platforms() -> [&'static str; 6] {
    [
        PLATFORM_GITHUB,
        PLATFORM_GITLAB,
        PLATFORM_BITBUCKET,
        PLATFORM_GITEA,
        PLATFORM_CODEBERG,
        PLATFORM_OTHER,
    ]
}

pub fn is_valid_platform(kind: &str) -> bool {
    let k = kind.to_lowercase();
    REGISTRY.iter().any(|p| p.kind == k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_detection() {
        assert_eq!(get_platform_display("GitLab", ""), "🦊 GitLab");
        assert_eq!(get_platform_display("gitea", "git.corp"), "🍵 git.corp");
        assert_eq!(get_platform_display("weird", ""), "🔗 Other");
        assert_eq!(
            detect_platform_from_url("git@bitbucket.org:a/b"),
            PLATFORM_BITBUCKET
        );
        assert!(is_valid_platform("Codeberg"));
        assert!(!is_valid_platform("svn"));
    }
}
