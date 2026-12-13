//! Port of `internal/ui/table.go`: the account table printed by `ghox list`.

use super::style::*;
use crate::account::{self, eq_fold};
use crate::config::{Account, HealthStatus};
use std::collections::HashMap;

const COL_WIDTHS: [usize; 6] = [10, 15, 12, 30, 12, 10];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountTableRow {
    pub status: String,
    pub name: String,
    pub platform: String,
    pub git_identity: String,
    pub auth_methods: String,
    pub health: String,
}

impl AccountTableRow {
    fn cells(&self) -> [&str; 6] {
        [
            &self.status,
            &self.name,
            &self.platform,
            &self.git_identity,
            &self.auth_methods,
            &self.health,
        ]
    }
}

const HEADER_STYLE: Style = Style::fg(ACCENT).bold();
const ACTIVE_ROW_STYLE: Style = Style::fg(SUCCESS).bold();

pub fn render_account_table(
    accounts: &[Account],
    active_account: &str,
    health: &HashMap<String, HealthStatus>,
) -> String {
    if accounts.is_empty() {
        return render_empty_account_list();
    }
    let mut rows = Vec::with_capacity(accounts.len());
    let mut active = Vec::with_capacity(accounts.len());
    for acc in accounts {
        let is_active = eq_fold(&acc.name, active_account);
        active.push(is_active);
        rows.push(build_account_row(acc, is_active, health.get(&acc.name)));
    }
    let mut widths = COL_WIDTHS;
    for r in &rows {
        for (c, cell) in r.cells().iter().enumerate() {
            if c == 3 {
                continue; // identity is truncated instead
            }
            widths[c] = widths[c].max(visible_width(cell) + 2);
        }
    }
    let mut out = render_header(&widths);
    out.push('\n');
    for (r, a) in rows.iter().zip(active) {
        out.push_str(&render_row(r, a, &widths));
        out.push('\n');
    }
    out
}

pub fn render_empty_account_list() -> String {
    format!(
        "{}\n{}{}",
        WARNING_STYLE.render("No accounts configured"),
        ACCENT_STYLE.render("ℹ "),
        TEXT_STYLE.render("Run 'ghox add' to add your first account")
    )
}

pub fn build_account_row(
    acc: &Account,
    is_active: bool,
    status: Option<&HealthStatus>,
) -> AccountTableRow {
    let (kind, domain) = match &acc.platform {
        Some(p) => (p.kind.as_str(), p.domain.as_str()),
        None => ("github", ""),
    };
    let git_identity = match (acc.git_user_name.is_empty(), acc.git_email.is_empty()) {
        (false, false) => format!("{} <{}>", acc.git_user_name, acc.git_email),
        (false, true) => acc.git_user_name.clone(),
        (true, false) => acc.git_email.clone(),
        (true, true) => MUTED_STYLE.render("-"),
    };
    let mut auth = Vec::new();
    if acc.ssh.is_some() {
        auth.push("🔑SSH");
    }
    if acc.token.is_some() {
        auth.push("🔐Token");
    }
    AccountTableRow {
        status: if is_active {
            SUCCESS_STYLE.render("✓ ACTIVE")
        } else {
            MUTED_STYLE.render("○")
        },
        name: acc.name.clone(),
        platform: account::get_platform_display(kind, domain),
        git_identity,
        auth_methods: if auth.is_empty() {
            MUTED_STYLE.render("-")
        } else {
            auth.join(" ")
        },
        health: account::format_health_display(&account::get_account_health(acc, status)),
    }
}

fn render_header(w: &[usize; 6]) -> String {
    let line: String = [
        "STATUS",
        "NAME",
        "PLATFORM",
        "GIT IDENTITY",
        "AUTH",
        "HEALTH",
    ]
    .iter()
    .zip(w)
    .map(|(h, w)| pad_right(h, *w))
    .collect();
    // lipgloss: bottom border as wide as the content
    let border = "─".repeat(visible_width(&line));
    format!(
        "{}\n{}",
        HEADER_STYLE.render(&line),
        MUTED_STYLE.render(&border)
    )
}

fn render_row(row: &AccountTableRow, is_active: bool, w: &[usize; 6]) -> String {
    let identity = truncate(&row.git_identity, w[3].saturating_sub(2));
    let cells = [
        pad_right(&row.status, w[0]),
        pad_right(&row.name, w[1]),
        pad_right(&row.platform, w[2]),
        pad_right(&identity, w[3]),
        pad_right(&row.auth_methods, w[4]),
        pad_right(&row.health, w[5]),
    ];
    let line = cells.concat();
    if is_active {
        ACTIVE_ROW_STYLE.render(&line)
    } else {
        TEXT_STYLE.render(&line)
    }
}

pub fn pad_right(s: &str, width: usize) -> String {
    let v = visible_width(s);
    if v >= width {
        return s.to_string();
    }
    format!("{s}{}", " ".repeat(width - v))
}

pub fn truncate(s: &str, max_len: usize) -> String {
    if visible_width(s) <= max_len {
        return s.to_string();
    }
    let runes: Vec<char> = s.chars().collect();
    if max_len >= 3 && runes.len() > max_len - 3 {
        return runes[..max_len - 3].iter().collect::<String>() + "...";
    }
    s.to_string()
}

pub fn render_account_summary(total: usize, active_account: &str) -> String {
    let mut summary = format!("Total accounts: {total}");
    if !active_account.is_empty() {
        summary.push_str(&format!(
            " | Active: {}",
            SUCCESS_STYLE.render(active_account)
        ));
    }
    format!(
        "{}{}",
        ACCENT_STYLE.render("ℹ "),
        TEXT_STYLE.render(&summary)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_by_runes() {
        assert_eq!(truncate("abcdefghij", 8), "abcde...");
        assert_eq!(truncate("abc", 8), "abc");
        assert_eq!(pad_right("ab", 4), "ab  ");
    }
}
