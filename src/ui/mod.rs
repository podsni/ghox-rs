//! Port of `internal/ui`: messages, prompts, spinner, selector and the account table.

pub mod selector;
pub mod spinner;
pub mod style;
pub mod table;

pub use selector::{run_selector, SelectorError, SelectorItem};
pub use spinner::Spinner;
pub use style::*;

use std::io::{BufRead, IsTerminal, Write};

const ASCII_TITLE: &str = "
 ██████╗ ██╗  ██╗ ██████╗ ██╗  ██╗
██╔════╝ ██║  ██║██╔═══██╗╚██╗██╔╝
██║  ███╗███████║██║   ██║ ╚███╔╝ 
██║   ██║██╔══██║██║   ██║ ██╔██╗ 
╚██████╔╝██║  ██║╚██████╔╝██╔╝ ██╗
 ╚═════╝ ╚═╝  ╚═╝ ╚═════╝ ╚═╝  ╚═╝";

/// Turns on ANSI escape processing (Windows consoles; a no-op elsewhere).
pub fn enable_ansi() {
    #[cfg(windows)]
    {
        let _ = crossterm::ansi_support::supports_ansi();
    }
}

/// True when stdout is a terminal (spinners and progress bars only draw then).
pub fn is_terminal() -> bool {
    std::io::stdout().is_terminal()
}

/// True when stdin is a terminal (selectors and confirmations need one).
pub fn stdin_is_terminal() -> bool {
    std::io::stdin().is_terminal()
}

pub fn show_title() {
    let lines: Vec<&str> = ASCII_TITLE.split('\n').collect();
    let half = lines.len() / 2;
    for (i, line) in lines.iter().enumerate() {
        if i < half {
            println!("{}", PRIMARY_STYLE.render(line));
        } else {
            println!("{}", SECONDARY_STYLE.render(line));
        }
    }
    println!(
        "{}",
        MUTED_STYLE.render("✨ GitHub Account Switcher & Universal Downloader ✨")
    );
    println!();
}

/// Kinds of boxes drawn by [`show_box`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoxKind {
    Info,
    Success,
    Warning,
    Error,
}

pub fn show_box(content: &str, title: &str, kind: BoxKind) {
    let color = match kind {
        BoxKind::Success => SUCCESS,
        BoxKind::Warning => WARNING,
        BoxKind::Error => ERROR,
        BoxKind::Info => PRIMARY,
    };
    if !title.is_empty() {
        println!(
            "{}",
            Style::fg(color).bold().render(&format!("┌─ {title} ─┐"))
        );
    }
    println!("{}", render_box(content, color));
    println!();
}

pub fn show_success(message: &str) {
    println!(
        "{}{}",
        SUCCESS_STYLE.render("✓ "),
        TEXT_STYLE.render(message)
    );
}

pub fn show_error(message: &str) {
    println!("{}{}", ERROR_STYLE.render("✗ "), TEXT_STYLE.render(message));
}

pub fn show_warning(message: &str) {
    println!(
        "{}{}",
        WARNING_STYLE.render("⚠ "),
        TEXT_STYLE.render(message)
    );
}

pub fn show_info(message: &str) {
    println!(
        "{}{}",
        ACCENT_STYLE.render("ℹ "),
        TEXT_STYLE.render(message)
    );
}

pub fn show_section(title: &str) {
    println!();
    println!("{}", SECTION_STYLE.render(&format!("▶ {title}")));
    println!("{}", MUTED_STYLE.render(&"─".repeat(50)));
    println!();
}

pub fn show_separator() {
    println!("{}", MUTED_STYLE.render(&"─".repeat(60)));
}

pub fn show_list(items: &[String]) {
    for (i, item) in items.iter().enumerate() {
        println!(
            "  {} {} {}",
            ACCENT_STYLE.render("●"),
            DIM_STYLE.render(&format!("[{}]", i + 1)),
            TEXT_STYLE.render(item)
        );
    }
    println!();
}

pub fn show_key_value(key: &str, value: &str) {
    println!("{}: {}", ACCENT_STYLE.render(key), TEXT_STYLE.render(value));
}

pub fn show_indented_key_value(key: &str, value: &str, indent: usize) {
    println!(
        "{}{}: {}",
        "  ".repeat(indent),
        MUTED_STYLE.render(key),
        TEXT_STYLE.render(value)
    );
}

/// Reads one line from stdin, trimmed; "" at end of input.
pub fn read_line() -> String {
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().to_string()
}

pub fn print_prompt(text: String) {
    print!("{text}");
    let _ = std::io::stdout().flush();
}

pub fn confirm(message: &str) -> bool {
    print_prompt(format!(
        "{} {} [y/N]: ",
        PRIMARY_STYLE.render("◉"),
        TEXT_STYLE.render(message)
    ));
    let r = read_line().to_lowercase();
    r == "y" || r == "yes"
}

pub fn prompt(message: &str) -> String {
    print_prompt(format!(
        "{} {}: ",
        PRIMARY_STYLE.render("◇"),
        TEXT_STYLE.render(message)
    ));
    read_line()
}

pub fn prompt_with_default(message: &str, default: &str) -> String {
    if default.is_empty() {
        print_prompt(format!(
            "{} {}: ",
            PRIMARY_STYLE.render("◇"),
            TEXT_STYLE.render(message)
        ));
    } else {
        print_prompt(format!(
            "{} {} [{}]: ",
            PRIMARY_STYLE.render("◇"),
            TEXT_STYLE.render(message),
            DIM_STYLE.render(default)
        ));
    }
    let r = read_line();
    if r.is_empty() {
        default.to_string()
    } else {
        r
    }
}

/// Reads a secret without echo when stdin is a terminal.
pub fn prompt_password(message: &str) -> String {
    print_prompt(format!(
        "{} {}: ",
        PRIMARY_STYLE.render("◇"),
        TEXT_STYLE.render(message)
    ));
    if stdin_is_terminal() {
        let secret = selector::read_secret();
        println!();
        return secret.map(|s| s.trim().to_string()).unwrap_or_default();
    }
    read_line()
}
