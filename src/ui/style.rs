//! The subset of lipgloss rendering that ghox relies on.
//!
//! Colors are emitted only when stdout is a terminal (lipgloss/termenv pick the
//! Ascii profile otherwise), so piped output is plain text. Multi-line strings
//! are padded to their widest line and tabs become four spaces, as lipgloss does.

use std::io::IsTerminal;
use std::sync::OnceLock;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub const PRIMARY: Rgb = Rgb(0xF2, 0x5D, 0x94);
pub const SECONDARY: Rgb = Rgb(0xFF, 0x9F, 0x40);
pub const ACCENT: Rgb = Rgb(0x00, 0xD9, 0xFF);
pub const SUCCESS: Rgb = Rgb(0x00, 0xFF, 0x88);
pub const WARNING: Rgb = Rgb(0xFF, 0xCC, 0x00);
pub const ERROR: Rgb = Rgb(0xFF, 0x6B, 0x6B);
pub const MUTED: Rgb = Rgb(0x66, 0x66, 0x66);
pub const TEXT: Rgb = Rgb(0xFF, 0xFF, 0xFF);
pub const DIM: Rgb = Rgb(0x88, 0x88, 0x88);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Profile {
    Ascii,
    Ansi,
    Ansi256,
    TrueColor,
}

fn profile() -> Profile {
    static P: OnceLock<Profile> = OnceLock::new();
    *P.get_or_init(|| {
        let tty = std::io::stdout().is_terminal();
        // A Windows console that cannot process escape sequences gets plain text.
        let vt = !cfg!(windows) || windows_vt_enabled(tty);
        detect_profile(tty && vt, cfg!(windows), |k| std::env::var(k).ok())
    })
}

#[cfg(windows)]
fn windows_vt_enabled(tty: bool) -> bool {
    !tty || crossterm::ansi_support::supports_ansi()
}

#[cfg(not(windows))]
fn windows_vt_enabled(_tty: bool) -> bool {
    true
}

/// The color profile termenv (used by the Go original) picks for an environment.
///
/// `NO_COLOR` (any value) and `CLICOLOR=0` switch colors off, `CLICOLOR_FORCE`
/// (any value but `0`) turns basic ANSI on even for pipes, and an unknown or
/// empty `TERM` means no colors on Unix. Windows consoles always get true color.
fn detect_profile(tty: bool, windows: bool, env: impl Fn(&str) -> Option<String>) -> Profile {
    let get = |k: &str| env(k).unwrap_or_default();
    let forced = {
        let f = get("CLICOLOR_FORCE");
        !f.is_empty() && f != "0"
    };
    if !get("NO_COLOR").is_empty() || (get("CLICOLOR") == "0" && !forced) {
        return Profile::Ascii;
    }
    let detected = if !tty {
        Profile::Ascii
    } else if windows {
        Profile::TrueColor
    } else {
        let term = get("TERM");
        match get("COLORTERM").to_lowercase().as_str() {
            "24bit" | "truecolor" => Profile::TrueColor,
            "yes" | "true" => Profile::Ansi256,
            _ => match term.as_str() {
                "alacritty" | "contour" | "rio" | "wezterm" | "xterm-ghostty" | "xterm-kitty" => {
                    Profile::TrueColor
                }
                "linux" | "xterm" => Profile::Ansi,
                t if t.contains("256color") => Profile::Ansi256,
                t if t.contains("color") || t.contains("ansi") => Profile::Ansi,
                _ => Profile::Ascii,
            },
        }
    };
    if forced && detected == Profile::Ascii {
        Profile::Ansi
    } else {
        detected
    }
}

/// True when styled output carries ANSI escapes.
pub fn colors_enabled() -> bool {
    profile() != Profile::Ascii
}

fn ansi256(c: Rgb) -> u8 {
    let to6 = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            (v - 35) / 40
        }
    };
    let (r, g, b) = (to6(c.0), to6(c.1), to6(c.2));
    let cube = 16 + 36 * r + 6 * g + b;
    if c.0 == c.1 && c.1 == c.2 {
        if c.0 < 8 {
            return 16;
        }
        if c.0 > 248 {
            return 231;
        }
        return 232 + (c.0 - 8) / 10;
    }
    cube
}

fn ansi16(c: Rgb) -> u8 {
    let bright = (c.0 as u16 + c.1 as u16 + c.2 as u16) / 3 > 127;
    let bit = |v: u8| u8::from(v > 127);
    let idx = bit(c.0) | (bit(c.1) << 1) | (bit(c.2) << 2);
    if bright {
        90 + idx
    } else {
        30 + idx
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    pub fg: Option<Rgb>,
    pub bold: bool,
}

impl Style {
    pub const fn fg(c: Rgb) -> Self {
        Style {
            fg: Some(c),
            bold: false,
        }
    }
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn sequence(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if self.bold {
            parts.push("1".into());
        }
        if let Some(c) = self.fg {
            match profile() {
                Profile::Ascii => {}
                Profile::TrueColor => parts.push(format!("38;2;{};{};{}", c.0, c.1, c.2)),
                Profile::Ansi256 => parts.push(format!("38;5;{}", ansi256(c))),
                Profile::Ansi => parts.push(ansi16(c).to_string()),
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(";"))
        }
    }

    fn styled_line(&self, line: &str) -> String {
        if profile() == Profile::Ascii {
            return line.to_string();
        }
        match self.sequence() {
            Some(seq) => format!("\x1b[{seq}m{line}\x1b[0m"),
            None => line.to_string(),
        }
    }

    /// lipgloss `Style.Render`.
    pub fn render(&self, s: &str) -> String {
        let s = s.replace('\t', "    ");
        let lines: Vec<&str> = s.split('\n').collect();
        if lines.len() == 1 {
            return self.styled_line(lines[0]);
        }
        let width = lines.iter().map(|l| visible_width(l)).max().unwrap_or(0);
        lines
            .iter()
            .map(|l| {
                let pad = width.saturating_sub(visible_width(l));
                format!("{}{}", self.styled_line(l), " ".repeat(pad))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Display width ignoring ANSI escape sequences (lipgloss.Width, per rune).
pub fn visible_width(s: &str) -> usize {
    s.lines_with_breaks_max_width()
}

trait MaxWidth {
    fn lines_with_breaks_max_width(&self) -> usize;
}

impl MaxWidth for str {
    fn lines_with_breaks_max_width(&self) -> usize {
        self.split('\n').map(line_width).max().unwrap_or(0)
    }
}

fn line_width(s: &str) -> usize {
    let mut w = 0;
    let mut in_esc = false;
    for c in s.chars() {
        if c == '\x1b' {
            in_esc = true;
            continue;
        }
        if in_esc {
            if c.is_ascii_alphabetic() {
                in_esc = false;
            }
            continue;
        }
        w += c.width().unwrap_or(0);
    }
    w
}

pub const PRIMARY_STYLE: Style = Style::fg(PRIMARY);
pub const SECONDARY_STYLE: Style = Style::fg(SECONDARY);
pub const ACCENT_STYLE: Style = Style::fg(ACCENT);
pub const SUCCESS_STYLE: Style = Style::fg(SUCCESS);
pub const WARNING_STYLE: Style = Style::fg(WARNING);
pub const ERROR_STYLE: Style = Style::fg(ERROR);
pub const MUTED_STYLE: Style = Style::fg(MUTED);
pub const TEXT_STYLE: Style = Style::fg(TEXT);
pub const DIM_STYLE: Style = Style::fg(DIM);
pub const BOLD_PRIMARY_STYLE: Style = Style::fg(PRIMARY).bold();
pub const BOLD_TEXT_STYLE: Style = Style::fg(TEXT).bold();
pub const SECTION_STYLE: Style = Style::fg(ACCENT).bold();

pub fn primary(s: &str) -> String {
    PRIMARY_STYLE.render(s)
}
pub fn secondary(s: &str) -> String {
    SECONDARY_STYLE.render(s)
}
pub fn accent(s: &str) -> String {
    ACCENT_STYLE.render(s)
}
pub fn success(s: &str) -> String {
    SUCCESS_STYLE.render(s)
}
pub fn warning(s: &str) -> String {
    WARNING_STYLE.render(s)
}
pub fn error(s: &str) -> String {
    ERROR_STYLE.render(s)
}
pub fn muted(s: &str) -> String {
    MUTED_STYLE.render(s)
}
pub fn dim(s: &str) -> String {
    DIM_STYLE.render(s)
}
pub fn bold(s: &str) -> String {
    BOLD_TEXT_STYLE.render(s)
}

/// A rounded box with padding (1, 2), as lipgloss draws `BoxStyle`.
pub fn render_box(content: &str, border: Rgb) -> String {
    let content = TEXT_STYLE.render(content);
    let lines: Vec<&str> = content.split('\n').collect();
    let inner = lines.iter().map(|l| visible_width(l)).max().unwrap_or(0) + 4;
    let b = Style::fg(border);
    let mut out = Vec::new();
    out.push(b.render(&format!("╭{}╮", "─".repeat(inner))));
    let blank = format!("{}{}{}", b.render("│"), " ".repeat(inner), b.render("│"));
    out.push(blank.clone());
    for l in &lines {
        let pad = inner - 4 - visible_width(l);
        out.push(format!(
            "{}  {}{}  {}",
            b.render("│"),
            l,
            " ".repeat(pad),
            b.render("│")
        ));
    }
    out.push(blank);
    out.push(b.render(&format!("╰{}╯", "─".repeat(inner))));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_line_render_pads_to_widest_line() {
        let s = Style::fg(TEXT);
        // tests run without a terminal on stdout, so no escapes are added
        assert_eq!(s.render("ab\n\tc\n"), "ab   \n    c\n     ");
        assert_eq!(s.render("one"), "one");
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn color_profile_follows_termenv_rules() {
        let xterm = [("TERM", "xterm-256color")];
        assert_eq!(
            detect_profile(true, false, env_of(&xterm)),
            Profile::Ansi256
        );
        assert_eq!(detect_profile(false, false, env_of(&xterm)), Profile::Ascii);
        // NO_COLOR with any non-empty value, and CLICOLOR=0, win over the terminal
        let no_color = [("TERM", "xterm-256color"), ("NO_COLOR", "1")];
        assert_eq!(
            detect_profile(true, false, env_of(&no_color)),
            Profile::Ascii
        );
        let empty_no_color = [("TERM", "xterm-256color"), ("NO_COLOR", "")];
        assert_eq!(
            detect_profile(true, false, env_of(&empty_no_color)),
            Profile::Ansi256
        );
        let clicolor0 = [("TERM", "xterm-256color"), ("CLICOLOR", "0")];
        assert_eq!(
            detect_profile(true, false, env_of(&clicolor0)),
            Profile::Ascii
        );
        // CLICOLOR_FORCE turns colors on for pipes and dumb terminals, but not over NO_COLOR
        let forced = [("TERM", "dumb"), ("CLICOLOR_FORCE", "1")];
        assert_eq!(detect_profile(false, false, env_of(&forced)), Profile::Ansi);
        assert_eq!(detect_profile(true, false, env_of(&forced)), Profile::Ansi);
        let forced_off = [("TERM", "xterm"), ("CLICOLOR_FORCE", "0")];
        assert_eq!(
            detect_profile(false, false, env_of(&forced_off)),
            Profile::Ascii
        );
        let both = [("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")];
        assert_eq!(detect_profile(false, false, env_of(&both)), Profile::Ascii);
        let beats_clicolor0 = [("CLICOLOR_FORCE", "1"), ("CLICOLOR", "0")];
        assert_eq!(
            detect_profile(false, false, env_of(&beats_clicolor0)),
            Profile::Ansi
        );
        // unknown or missing TERM: plain text; truecolor hints and Windows: 24-bit
        assert_eq!(detect_profile(true, false, env_of(&[])), Profile::Ascii);
        assert_eq!(
            detect_profile(true, false, env_of(&[("TERM", "vt100")])),
            Profile::Ascii
        );
        assert_eq!(
            detect_profile(true, false, env_of(&[("TERM", "linux")])),
            Profile::Ansi
        );
        let truecolor = [("TERM", "screen"), ("COLORTERM", "truecolor")];
        assert_eq!(
            detect_profile(true, false, env_of(&truecolor)),
            Profile::TrueColor
        );
        assert_eq!(detect_profile(true, true, env_of(&[])), Profile::TrueColor);
        assert_eq!(detect_profile(false, true, env_of(&[])), Profile::Ascii);
    }

    #[test]
    fn width_counts_wide_runes() {
        assert_eq!(visible_width("🔑SSH"), 5);
        assert_eq!(visible_width("\x1b[1mab\x1b[0m"), 2);
        assert_eq!(visible_width("✓ ACTIVE"), 8);
    }
}
