//! Port of `commands/git_shortcuts.go`.

use super::{set_exit_status, show_failure};
use crate::cli::{Args, Cmd};
use crate::{git, shell, ui};

fn simple(use_: &str, short: &str, args: &'static [&'static str]) -> Cmd {
    Cmd::new(use_).short(short).run(move |_| {
        run_git(args);
    })
}

fn with_message(
    use_: &str,
    short: &str,
    info: &'static str,
    args: &'static [&'static str],
    done: &'static str,
) -> Cmd {
    Cmd::new(use_).short(short).run(move |_| {
        ui::show_info(info);
        if run_git(args) {
            ui::show_success(done);
        }
    })
}

/// The shortcut commands, in the order the Go original registers them.
pub fn git_shortcuts() -> Vec<Cmd> {
    vec![
        simple("gs", "git status", &["status"]),
        simple("gb", "git branch", &["branch"]),
        simple("gba", "git branch -a", &["branch", "-a"]),
        simple("gbr", "git branch -r", &["branch", "-r"]),
        with_message(
            "gf",
            "git fetch origin",
            "Fetching from origin...",
            &["fetch", "origin"],
            "Fetch completed",
        ),
        with_message(
            "gp",
            "git pull",
            "Pulling from remote...",
            &["pull"],
            "Pull completed",
        ),
        with_message(
            "gpr",
            "git pull --rebase",
            "Pulling with rebase...",
            &["pull", "--rebase"],
            "Pull completed",
        ),
        Cmd::new("gco [branch]")
            .short("git checkout")
            .args(Args::Exact(1))
            .run(|inv| {
                run_git(&["checkout", &inv.args[0]]);
            }),
        Cmd::new("gcb [branch]")
            .short("git checkout -b (create new branch)")
            .args(Args::Exact(1))
            .run(|inv| {
                run_git(&["checkout", "-b", &inv.args[0]]);
            }),
        simple("gl", "git log --oneline", &["log", "--oneline", "-20"]),
        simple("gd", "git diff", &["diff"]),
        simple("gds", "git diff --staged", &["diff", "--staged"]),
        Cmd::new("shove [message]")
            .short("git add, commit, and push")
            .args(Args::Min(1))
            .run(|inv| run_shove(&inv.args.join(" "), false)),
        Cmd::new("shovenc [message]")
            .short("git add, commit, and push (no confirm)")
            .args(Args::Min(1))
            .run(|inv| run_shove(&inv.args.join(" "), true)),
        Cmd::new("setname [name]")
            .short("Set global git user.name")
            .args(Args::Min(1))
            .run(|inv| {
                let name = inv.args.join(" ");
                if let Err(e) = git::set_global_identity(&name, "") {
                    show_failure(&format!("Failed: {e}"));
                    return;
                }
                ui::show_success(&format!("Git user.name set to: {name}"));
            }),
        Cmd::new("setmail [email]")
            .short("Set global git user.email")
            .args(Args::Exact(1))
            .run(|inv| {
                let email = &inv.args[0];
                if !email.contains('@') {
                    ui::show_warning(&format!("'{email}' does not look like an email address"));
                }
                if let Err(e) = git::set_global_identity("", email) {
                    show_failure(&format!("Failed: {e}"));
                    return;
                }
                ui::show_success(&format!("Git user.email set to: {email}"));
            }),
        Cmd::new("showconfig").short("Show git configuration").run(
            |_| match git::get_config_list() {
                Ok(out) => println!("{out}"),
                Err(e) => show_failure(&format!("Failed: {e}")),
            },
        ),
        simple("gst", "git stash", &["stash"]),
        simple("gstp", "git stash pop", &["stash", "pop"]),
        simple("greset", "git reset HEAD", &["reset", "HEAD"]),
    ]
}

/// Runs git attached to the terminal; on failure records git's exit status.
pub fn run_git(args: &[&str]) -> bool {
    match shell::run_interactive("git", args) {
        Ok(()) => true,
        Err(e) => {
            let mut code = e.code;
            if code <= 0 {
                code = 1;
                show_failure(&format!("Failed to run git: {e}"));
            }
            set_exit_status(code);
            false
        }
    }
}

pub fn run_shove(message: &str, no_confirm: bool) {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !git::is_git_repo(&cwd) {
        show_failure("Not in a git repository");
        return;
    }
    if message.is_empty() {
        show_failure("Commit message is required");
        return;
    }
    ui::show_info("Adding files...");
    if let Err(e) = shell::run("git", &["add", "-A"]) {
        show_failure(&format!("Failed to add files: {e}"));
        return;
    }
    ui::show_success("Files added");
    if shell::run("git", &["diff", "--cached", "--quiet"]).is_ok() {
        ui::show_info("Nothing new to commit");
    } else {
        ui::show_info(&format!("Committing: {message}"));
        if let Err(e) = shell::run("git", &["commit", "-m", message]) {
            show_failure(&format!(
                "Failed to commit: {} {}",
                e.message,
                e.stdout.trim()
            ));
            return;
        }
        ui::show_success("Committed successfully");
    }
    let push: &[&str] = if shell::run(
        "git",
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .is_err()
    {
        &["push", "-u", "origin", "HEAD"]
    } else {
        &["push", "origin"]
    };
    if no_confirm || ui::confirm("Push to origin?") {
        ui::show_info("Pushing to origin...");
        if !run_git(push) {
            show_failure("Failed to push");
            return;
        }
        ui::show_success("Pushed successfully");
    } else {
        ui::show_warning("Push cancelled");
    }
}
