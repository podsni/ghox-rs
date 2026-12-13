//! Port of `internal/shell`: run external commands the way the Go original does.
//!
//! Error texts follow Go's `os/exec` (`exit status 128: <stderr>`), since they
//! reach the user inside messages such as "Failed to add files: ...".

use std::io::Write;
use std::process::{Command, ExitStatus, Stdio};

/// A failed command: the message Go would print and whatever it wrote to stdout.
#[derive(Debug, Clone)]
pub struct CmdError {
    pub message: String,
    pub stdout: String,
    /// The exit code, or -1 when the process did not start or was killed.
    pub code: i32,
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CmdError {}

fn start_error(name: &str, err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::NotFound {
        format!("exec: \"{name}\": executable file not found in $PATH")
    } else {
        format!("fork/exec {name}: {err}")
    }
}

/// Go's `ExitError.Error()`.
pub fn status_text(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit status {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal: {}", signal_name(sig));
        }
    }
    "exit status -1".into()
}

#[cfg(unix)]
fn signal_name(sig: i32) -> String {
    match sig {
        1 => "hangup".into(),
        2 => "interrupt".into(),
        9 => "killed".into(),
        13 => "broken pipe".into(),
        15 => "terminated".into(),
        n => format!("signal {n}"),
    }
}

fn flush_stdout() {
    let _ = std::io::stdout().flush();
}

fn capture(mut cmd: Command, name: &str) -> Result<String, CmdError> {
    flush_stdout();
    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd.output().map_err(|e| CmdError {
        message: start_error(name, &e),
        stdout: String::new(),
        code: -1,
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout.trim().to_string());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut message = status_text(&out.status);
    if !stderr.is_empty() {
        message = format!("{message}: {}", stderr.trim());
    }
    Err(CmdError {
        message,
        stdout,
        code: out.status.code().unwrap_or(-1),
    })
}

/// Runs a command with stdin attached; returns trimmed stdout.
pub fn run(name: &str, args: &[&str]) -> Result<String, CmdError> {
    let mut cmd = Command::new(name);
    cmd.args(args);
    capture(cmd, name)
}

/// Like [`run`] in `dir`.
pub fn run_in_dir(dir: &str, name: &str, args: &[&str]) -> Result<String, CmdError> {
    let mut cmd = Command::new(name);
    cmd.args(args);
    if !dir.is_empty() {
        cmd.current_dir(dir);
    }
    capture(cmd, name)
}

fn combined(mut cmd: Command, name: &str) -> (String, Result<(), CmdError>) {
    flush_stdout();
    // stdout and stderr share one pipe, so their output interleaves as written
    let (mut reader, writer) = match os_pipe::pipe() {
        Ok(p) => p,
        Err(e) => {
            return (
                String::new(),
                Err(CmdError {
                    message: e.to_string(),
                    stdout: String::new(),
                    code: -1,
                }),
            )
        }
    };
    let writer2 = match writer.try_clone() {
        Ok(w) => w,
        Err(e) => {
            return (
                String::new(),
                Err(CmdError {
                    message: e.to_string(),
                    stdout: String::new(),
                    code: -1,
                }),
            )
        }
    };
    cmd.stdin(Stdio::null()).stdout(writer).stderr(writer2);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return (
                String::new(),
                Err(CmdError {
                    message: start_error(name, &e),
                    stdout: String::new(),
                    code: -1,
                }),
            )
        }
    };
    drop(cmd);
    let mut buf = Vec::new();
    let _ = std::io::Read::read_to_end(&mut reader, &mut buf);
    let output = String::from_utf8_lossy(&buf).into_owned();
    match child.wait() {
        Ok(st) if st.success() => (output, Ok(())),
        Ok(st) => {
            let code = st.code().unwrap_or(-1);
            (
                output.clone(),
                Err(CmdError {
                    message: status_text(&st),
                    stdout: output,
                    code,
                }),
            )
        }
        Err(e) => (
            output,
            Err(CmdError {
                message: e.to_string(),
                stdout: String::new(),
                code: -1,
            }),
        ),
    }
}

/// Runs a command and returns stdout and stderr combined (Go's `shell.Exec`).
pub fn exec(name: &str, args: &[&str]) -> (String, Result<(), CmdError>) {
    let mut cmd = Command::new(name);
    cmd.args(args);
    combined(cmd, name)
}

/// Runs a command attached to this terminal.
pub fn run_interactive(name: &str, args: &[&str]) -> Result<(), CmdError> {
    flush_stdout();
    let status = Command::new(name)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| CmdError {
            message: start_error(name, &e),
            stdout: String::new(),
            code: -1,
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(CmdError {
            message: status_text(&status),
            stdout: String::new(),
            code: status.code().unwrap_or(-1),
        })
    }
}

/// True when `name` resolves on PATH.
pub fn command_exists(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let p = dir.join(name);
        p.is_file() || (cfg!(windows) && dir.join(format!("{name}.exe")).is_file())
    })
}
