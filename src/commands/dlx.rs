//! Port of `commands/dlx.go`: the universal downloader.

use super::show_failure;
use crate::cli::{Args, Cmd};
use crate::download::{self, git::GitOptions, git::ReleaseOptions, Options};
use crate::ui;

pub fn new_dlx_cmd() -> Cmd {
    Cmd::new("dlx [url]")
        .short("Universal file downloader")
        .long("Download files from any URL (HTTP/HTTPS) or Git repositories")
        .args(Args::Max(1))
        .string_flag("output", "o", "", "Output filename")
        .string_flag("dir", "d", "", "Output directory")
        .bool_flag("overwrite", "w", "Overwrite existing files")
        .bool_flag("info", "i", "Show file info before download")
        .run(|inv| {
            let Some(url) = inv.args.first() else {
                run_dlx_menu();
                return;
            };
            let opts = Options {
                output: inv.get_string("output"),
                output_dir: inv.get_string("dir"),
                overwrite: inv.get_bool("overwrite"),
                show_progress: true,
                show_info: inv.get_bool("info"),
                follow_redirects: true,
                ..Options::default()
            };
            if let Err(e) = download::from_url(url, &opts) {
                show_failure(&e);
            }
        })
        .sub(
            Cmd::new("file [url]")
                .short("Download a single file from Git repository")
                .args(Args::Exact(1))
                .string_flag("branch", "b", "", "Branch/tag/commit")
                .string_flag("output", "o", "", "Output filename")
                .string_flag("dir", "d", "", "Output directory")
                .run(|inv| {
                    let opts = GitOptions {
                        branch: inv.get_string("branch"),
                        output: inv.get_string("output"),
                        output_dir: inv.get_string("dir"),
                        ..GitOptions::default()
                    };
                    if let Err(e) = download::git::git_file(&inv.args[0], &opts) {
                        show_failure(&e);
                    }
                }),
        )
        .sub(
            Cmd::new("dir [url]")
                .short("Download a directory from Git repository")
                .args(Args::Exact(1))
                .string_flag("branch", "b", "", "Branch/tag/commit")
                .string_flag("dir", "d", "", "Output directory")
                .int_flag("depth", "n", 10, "Max directory depth")
                .run(|inv| {
                    let opts = GitOptions {
                        branch: inv.get_string("branch"),
                        output_dir: inv.get_string("dir"),
                        depth: inv.get_int("depth"),
                        ..GitOptions::default()
                    };
                    if let Err(e) = download::git::git_directory(&inv.args[0], &opts) {
                        show_failure(&e);
                    }
                }),
        )
        .sub(
            Cmd::new("release [repo-url]")
                .short("Download release assets from GitHub")
                .args(Args::Exact(1))
                .string_flag("version", "v", "", "Release version/tag (default: latest)")
                .string_flag("asset", "a", "", "Download every asset whose name contains this text (no prompt)")
                .string_flag("dir", "d", "", "Output directory")
                .bool_flag("list", "l", "List assets only")
                .run(|inv| {
                    let opts = ReleaseOptions {
                        version: inv.get_string("version"),
                        asset: inv.get_string("asset"),
                        output_dir: inv.get_string("dir"),
                        list_only: inv.get_bool("list"),
                    };
                    if let Err(e) = download::git::git_release(&inv.args[0], &opts) {
                        show_failure(&e);
                    }
                }),
        )
        .sub(
            Cmd::new("list [file]")
                .short("Download files from a URL list file")
                .long("Download every URL in a text file (one per line; empty lines and lines starting with # are skipped).")
                .example("  ghox dlx list urls.txt -d downloads")
                .args(Args::Exact(1))
                .string_flag("dir", "d", "", "Output directory")
                .bool_flag("overwrite", "w", "Overwrite existing files")
                .run(|inv| {
                    if let Err(e) = download_from_file_list(&inv.args[0], &inv.get_string("dir"), inv.get_bool("overwrite")) {
                        show_failure(&e);
                    }
                }),
        )
}

pub fn download_from_file_list(
    file_path: &str,
    output_dir: &str,
    overwrite: bool,
) -> Result<(), String> {
    let data = std::fs::read(file_path).map_err(|e| {
        format!(
            "failed to read file list: {}",
            crate::config::go_io_error("open", file_path, &e)
        )
    })?;
    let text = String::from_utf8_lossy(&data);
    let urls: Vec<String> = text
        .split('\n')
        .map(go_trim_space)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect();
    if urls.is_empty() {
        return Err("no URLs found in file list".into());
    }
    let mut opts = download::default_options();
    opts.show_progress = true;
    opts.output_dir = output_dir.to_string();
    opts.overwrite = overwrite;
    download::multiple(&urls, &opts)
}

/// Go's `strings.TrimSpace` (Unicode white space).
fn go_trim_space(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

pub fn run_dlx_menu() {
    ui::show_section("Download (dlx)");
    let options = [
        "📥 Download from URL",
        "📄 Download file from Git repo",
        "📁 Download directory from Git repo",
        "🏷️  Download release assets",
        "📋 Download from URL list",
        "🔙 Back to main menu",
    ];
    println!("{}", ui::primary("Choose an action:"));
    for (i, o) in options.iter().enumerate() {
        println!("  {} {o}", ui::dim(&format!("[{}]", i + 1)));
    }
    println!();
    match ui::prompt("Enter choice (1-6)").as_str() {
        "1" => run_download_url(),
        "2" => run_download_git_file(),
        "3" => run_download_git_dir(),
        "4" => run_download_release(),
        "5" => run_download_from_list(),
        "6" => {}
        _ => ui::show_warning("Invalid choice"),
    }
}

fn required(prompt: &str, what: &str) -> Option<String> {
    let v = ui::prompt(prompt);
    if v.is_empty() {
        show_failure(&format!("{what} is required"));
        return None;
    }
    Some(v)
}

fn run_download_url() {
    let Some(url) = required("Enter URL to download", "URL") else {
        return;
    };
    let output = ui::prompt("Output filename (optional, press Enter for auto)");
    let output_dir = ui::prompt("Output directory (optional, press Enter for current)");
    let opts = Options {
        output,
        output_dir,
        show_progress: true,
        follow_redirects: true,
        ..Options::default()
    };
    if let Err(e) = download::from_url(&url, &opts) {
        show_failure(&e);
    }
}

fn run_download_git_file() {
    let Some(url) = required(
        "Enter Git file URL (e.g., https://github.com/user/repo/blob/main/file.txt)",
        "URL",
    ) else {
        return;
    };
    let branch = ui::prompt("Branch/tag/commit (optional, press Enter for default)");
    let output = ui::prompt("Output filename (optional)");
    let opts = GitOptions {
        branch,
        output,
        ..GitOptions::default()
    };
    if let Err(e) = download::git::git_file(&url, &opts) {
        show_failure(&e);
    }
}

fn run_download_git_dir() {
    let Some(url) = required(
        "Enter Git directory URL (e.g., https://github.com/user/repo/tree/main/src)",
        "URL",
    ) else {
        return;
    };
    let branch = ui::prompt("Branch/tag/commit (optional)");
    let output_dir = ui::prompt("Output directory (optional)");
    let opts = GitOptions {
        branch,
        output_dir,
        depth: 10,
        ..GitOptions::default()
    };
    if let Err(e) = download::git::git_directory(&url, &opts) {
        show_failure(&e);
    }
}

fn run_download_release() {
    let Some(url) = required(
        "Enter GitHub repo URL (e.g., https://github.com/user/repo)",
        "URL",
    ) else {
        return;
    };
    let version = ui::prompt("Version/tag (optional, press Enter for latest)");
    let asset = ui::prompt("Asset name filter (optional)");
    let output_dir = ui::prompt("Output directory (optional)");
    let opts = ReleaseOptions {
        version,
        asset,
        output_dir,
        list_only: false,
    };
    if let Err(e) = download::git::git_release(&url, &opts) {
        show_failure(&e);
    }
}

fn run_download_from_list() {
    let Some(path) = required("Enter path to URL list file", "File path") else {
        return;
    };
    let output_dir = ui::prompt("Output directory (optional, press Enter for current)");
    if let Err(e) = download_from_file_list(&path, &output_dir, false) {
        show_failure(&e);
    }
}
