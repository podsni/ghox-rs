//! Arrow-key list selector (the bubbletea selector of the Go original), drawn
//! inline with crossterm. Without a terminal on stdin it refuses, so scripts get
//! a clear error instead of a hang.

use super::style::{Style, ACCENT, MUTED, PRIMARY, TEXT};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use std::io::Write;

#[derive(Clone, Debug, Default)]
pub struct SelectorItem {
    pub title: String,
    pub description: String,
    pub value: String,
}

impl SelectorItem {
    pub fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        SelectorItem {
            title: title.into(),
            description: description.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectorError {
    Empty,
    NotInteractive,
    Io(String),
}

impl std::fmt::Display for SelectorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelectorError::Empty => f.write_str("nothing to select"),
            SelectorError::NotInteractive => f.write_str(
                "interactive selection needs a terminal (pass the account name as an argument instead)",
            ),
            SelectorError::Io(e) => f.write_str(e),
        }
    }
}

/// Outcome of a key press in the selector (the state machine of the Go model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Continue,
    Selected(usize),
    Cancelled,
}

/// Applies one key to the cursor; exposed for unit tests.
pub fn apply_key(cursor: &mut usize, len: usize, key: &KeyEvent) -> Step {
    let ctrl_c = key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
    match key.code {
        _ if ctrl_c => Step::Cancelled,
        KeyCode::Char('q') | KeyCode::Esc => Step::Cancelled,
        KeyCode::Up | KeyCode::Char('k') => {
            *cursor = if *cursor > 0 { *cursor - 1 } else { len - 1 };
            Step::Continue
        }
        KeyCode::Down | KeyCode::Char('j') => {
            *cursor = if *cursor + 1 < len { *cursor + 1 } else { 0 };
            Step::Continue
        }
        KeyCode::Home | KeyCode::Char('g') => {
            *cursor = 0;
            Step::Continue
        }
        KeyCode::End | KeyCode::Char('G') => {
            *cursor = len - 1;
            Step::Continue
        }
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('l') => Step::Selected(*cursor),
        _ => Step::Continue,
    }
}

fn view(title: &str, items: &[SelectorItem], cursor: usize) -> Vec<String> {
    let mut lines = vec![Style::fg(PRIMARY).bold().render(title), String::new()];
    for (i, item) in items.iter().enumerate() {
        let (prefix, style) = if i == cursor {
            ("▸ ", Style::fg(ACCENT).bold())
        } else {
            ("  ", Style::fg(TEXT))
        };
        lines.push(style.render(&format!("{prefix}{}", item.title)));
        if !item.description.is_empty() {
            lines.push(format!(
                "    {}",
                Style::fg(MUTED).render(&item.description)
            ));
        }
    }
    lines.push(String::new());
    lines.push(Style::fg(MUTED).render("↑/k up • ↓/j down • enter/l select • q/esc cancel"));
    lines
}

struct RawGuard;

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        print!("\x1b[?25h");
        let _ = std::io::stdout().flush();
    }
}

/// Shows the selector; returns the chosen index, or `None` when cancelled.
pub fn run_selector(title: &str, items: &[SelectorItem]) -> Result<Option<usize>, SelectorError> {
    if items.is_empty() {
        return Err(SelectorError::Empty);
    }
    if !super::stdin_is_terminal() {
        return Err(SelectorError::NotInteractive);
    }
    let mut out = std::io::stdout();
    terminal::enable_raw_mode().map_err(|e| SelectorError::Io(e.to_string()))?;
    let _guard = RawGuard;
    let _ = write!(out, "\x1b[?25l");
    let mut cursor = 0usize;
    let mut drawn = 0usize;
    let result = loop {
        if drawn > 0 {
            let _ = write!(out, "\x1b[{drawn}A\r\x1b[J");
        }
        let lines = view(title, items, cursor);
        drawn = lines.len();
        let _ = write!(out, "{}\r\n", lines.join("\r\n"));
        let _ = out.flush();
        let ev = event::read().map_err(|e| SelectorError::Io(e.to_string()))?;
        if let Event::Key(key) = ev {
            if key.kind == KeyEventKind::Release {
                continue;
            }
            match apply_key(&mut cursor, items.len(), &key) {
                Step::Continue => {}
                Step::Selected(i) => break Some(i),
                Step::Cancelled => break None,
            }
        }
    };
    // the finished view is empty, as in the Go selector
    let _ = write!(out, "\x1b[{drawn}A\r\x1b[J");
    let _ = out.flush();
    Ok(result)
}

/// Reads a line from the terminal without echoing it.
pub fn read_secret() -> Option<String> {
    terminal::enable_raw_mode().ok()?;
    let _guard = RawGuard;
    let mut secret = String::new();
    loop {
        match event::read().ok()? {
            Event::Key(KeyEvent {
                kind: KeyEventKind::Release,
                ..
            }) => {}
            Event::Key(key) => match key.code {
                KeyCode::Enter => break,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return None,
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                KeyCode::Backspace => {
                    secret.pop();
                }
                KeyCode::Char(c) => secret.push(c),
                _ => {}
            },
            Event::Paste(s) => secret.push_str(&s),
            _ => {}
        }
    }
    Some(secret)
}

/// Selects one of the strings; `None` when cancelled.
pub fn select_from_strings(
    title: &str,
    options: &[String],
) -> Result<Option<(usize, String)>, SelectorError> {
    let items: Vec<SelectorItem> = options
        .iter()
        .map(|o| SelectorItem::new(o.clone(), "", o.clone()))
        .collect();
    Ok(run_selector(title, &items)?.map(|i| (i, options[i].clone())))
}

pub fn select_ssh_key(
    keys: &[String],
    current: &str,
) -> Result<Option<(usize, String)>, SelectorError> {
    let items: Vec<SelectorItem> = keys
        .iter()
        .map(|k| {
            SelectorItem::new(
                k.clone(),
                if k == current {
                    "Currently selected"
                } else {
                    ""
                },
                k.clone(),
            )
        })
        .collect();
    Ok(run_selector("Select SSH Key", &items)?.map(|i| (i, keys[i].clone())))
}

pub fn select_account_interactive(
    accounts: &[String],
    active: &str,
) -> Result<Option<(usize, String)>, SelectorError> {
    let items: Vec<SelectorItem> = accounts
        .iter()
        .map(|a| {
            SelectorItem::new(
                a.clone(),
                if a == active { "● Active" } else { "" },
                a.clone(),
            )
        })
        .collect();
    Ok(run_selector("Select Account", &items)?.map(|i| (i, accounts[i].clone())))
}

/// "ssh" or "token"; empty when cancelled. A single method is chosen without asking.
pub fn select_method_interactive(has_ssh: bool, has_token: bool) -> Result<String, String> {
    let mut items = Vec::new();
    if has_ssh {
        items.push(SelectorItem::new(
            "🔑 SSH",
            "Use SSH key authentication",
            "ssh",
        ));
    }
    if has_token {
        items.push(SelectorItem::new(
            "🔐 Token (HTTPS)",
            "Use Personal Access Token",
            "token",
        ));
    }
    match items.len() {
        0 => Err("no authentication methods available".into()),
        1 => Ok(items[0].value.clone()),
        _ => Ok(run_selector("Select Authentication Method", &items)
            .map_err(|e| e.to_string())?
            .map(|i| items[i].value.clone())
            .unwrap_or_default()),
    }
}

/// Platform type; empty when cancelled.
pub fn select_platform_interactive() -> Result<String, SelectorError> {
    let items = [
        SelectorItem::new("🐙 GitHub", "github.com", "github"),
        SelectorItem::new("🦊 GitLab", "gitlab.com", "gitlab"),
        SelectorItem::new("🪣 Bitbucket", "bitbucket.org", "bitbucket"),
        SelectorItem::new("🍵 Gitea", "Self-hosted Gitea", "gitea"),
        SelectorItem::new("🏔️ Codeberg", "codeberg.org", "codeberg"),
        SelectorItem::new("🌐 Other", "Custom Git server", "other"),
    ];
    Ok(run_selector("Select Platform", &items)?
        .map(|i| items[i].value.clone())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn keys_move_and_wrap() {
        let mut c = 0;
        assert_eq!(apply_key(&mut c, 3, &key(KeyCode::Up)), Step::Continue);
        assert_eq!(c, 2);
        apply_key(&mut c, 3, &key(KeyCode::Char('j')));
        assert_eq!(c, 0);
        apply_key(&mut c, 3, &key(KeyCode::Char('G')));
        assert_eq!(c, 2);
        apply_key(&mut c, 3, &key(KeyCode::Char('g')));
        assert_eq!(c, 0);
        assert_eq!(
            apply_key(&mut c, 3, &key(KeyCode::Char('l'))),
            Step::Selected(0)
        );
        assert_eq!(apply_key(&mut c, 3, &key(KeyCode::Esc)), Step::Cancelled);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(apply_key(&mut c, 3, &ctrl_c), Step::Cancelled);
    }

    #[test]
    fn refuses_without_terminal() {
        // cargo test runs with stdin not attached to a terminal in CI
        if !crate::ui::stdin_is_terminal() {
            let items = [SelectorItem::new("a", "", "a")];
            assert_eq!(
                run_selector("t", &items),
                Err(SelectorError::NotInteractive)
            );
        }
        assert_eq!(run_selector("t", &[]), Err(SelectorError::Empty));
    }
}
