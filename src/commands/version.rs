//! `ghox version`.

use crate::cli::Cmd;

pub fn new_version_cmd() -> Cmd {
    Cmd::new("version")
        .short("Show version information")
        .run(|_| show_version())
}

pub fn show_version() {
    println!("ghox v{}", crate::VERSION);
    println!("Beautiful GitHub Account Switcher & Universal Downloader");
    println!("Interactive CLI tool for managing multiple GitHub accounts per repository");
    println!();
    println!("GitHub: https://github.com/podsni/ghox");
}
