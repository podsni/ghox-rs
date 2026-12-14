# ghox (Rust)

A Rust port of [ghox](https://github.com/podsni/ghox) v0.2.0: switch between
several GitHub/GitLab/Bitbucket/Gitea/Codeberg accounts per repository, manage
SSH keys, run Git shortcuts, and download files, Git paths and release assets.

The port keeps the Go version's behavior. It has the same commands, flags,
messages, exit codes and config file. On the recorded CLI surface its output is
byte for byte the same (see [Testing](#testing)).

## Install

### Download a release

Prebuilt binaries are on the [Releases](https://github.com/podsni/ghox-rs/releases)
page:

| Platform | Archive |
| --- | --- |
| Linux x86_64 | `ghox-linux-amd64.tar.gz` |
| Linux ARM64 | `ghox-linux-arm64.tar.gz` |
| Windows x86_64 | `ghox-windows-amd64.zip` |
| Windows ARM64 | `ghox-windows-arm64.zip` |
| macOS Apple Silicon | `ghox-darwin-arm64.tar.gz` |
| macOS Intel | `ghox-darwin-amd64.tar.gz` |

Each archive also has a `.sha256` file, and `checksums.txt` lists all of them.
Check a download with `sha256sum -c ghox-linux-amd64.tar.gz.sha256` (Linux) or
`shasum -a 256 -c ...` (macOS).

```bash
# Linux / macOS: unpack and put ghox on your PATH
tar -xzf ghox-linux-amd64.tar.gz
install -m 755 ghox-linux-amd64/ghox ~/.local/bin/ghox
```

```powershell
# Windows: unpack, then add the folder to your user PATH
Expand-Archive ghox-windows-amd64.zip -DestinationPath $env:LOCALAPPDATA\ghox
```

On macOS, if Gatekeeper refuses to run the unsigned binary, allow it with
`xattr -d com.apple.quarantine ghox-darwin-arm64/ghox`.

### Build from source

```bash
git clone https://github.com/podsni/ghox-rs
cargo install --path .          # builds the `ghox` binary into ~/.cargo/bin
# or
cargo build --release && cp target/release/ghox ~/.local/bin/
```

You need Rust 1.85 or newer. At run time it uses `git`, plus `ssh` and `ssh-keygen`
for the SSH features, the same tools the Go version uses.

## Usage

```text
ghox                         interactive menu
ghox <git-url> [dir]         clone and optionally set up an account
ghox list | status | log | health
ghox add | edit [account] | remove [account] [-y]
ghox switch [account] [-m ssh|token] [-f]
ghox test [account]
ghox ssh [generate|import|test|global|list]   ghox global-ssh
ghox dlx <url> [-o file] [-d dir] [-w] [-i]
ghox dlx file|dir|release|list ...
ghox update [--check] [--changelog] [--rollback] [-y] [-f]
ghox uninstall [--dry-run] [--purge] [--keep-config] [-f]
ghox gs gb gba gbr gf gp gpr gco gcb gl gd gds gst gstp greset
ghox shove <msg> | shovenc <msg> | setname <name> | setmail <email> | showconfig
ghox completion bash|zsh|fish|powershell
```

`ghox <command> --help` shows each command's flags.

## Compatibility with the Go version

- **Config:** both versions use the same file, `$XDG_CONFIG_HOME/ghox/config.json`
  (`~/.config/ghox/config.json`, or `%APPDATA%\ghox` on Windows). The Rust version
  writes it byte for byte as Go's `json.MarshalIndent` does: same field order,
  `omitempty` fields, HTML escaping, 0600 mode and an atomic replace. Each version
  reads the other's file. A config that is corrupt or has the wrong types is never
  overwritten, and the error text matches Go's. A config from an older name
  (`ghe`, `github-switch`) is migrated on first use.
- **Repository changes:** `switch` writes the same local git config
  (`user.*`, `core.sshCommand`, `credential.helper`), the same `~/.git-credentials`
  lines (0600) and the same `~/.ssh/config` blocks.
- **Update:** the release asset names, `checksums.txt` verification, the backup in
  `~/.ghox/backup/ghox.backup` and the fallback to the legacy `dwirx/ghex`
  releases all work as before.
- **Environment:** `GHOX_GITHUB_API` replaces `https://api.github.com` for
  `update`, as in Go. The Rust version also uses it for `dlx dir` and
  `dlx release`, so you can point them at a mirror or a test server.

## Platform notes

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Config | `$XDG_CONFIG_HOME/ghox` or `~/.config/ghox` | same (not `~/Library`, so it matches the Go version) | `%APPDATA%\ghox` |
| Home | `$HOME` | `$HOME` | `%USERPROFILE%` |
| SSH keys and config | `~/.ssh`, mode 0600 | same | `%USERPROFILE%\.ssh`; key ACL set with `icacls` |
| Update backup | `~/.ghox/backup/ghox.backup` | same | `%APPDATA%\ghox\backup\ghox.exe.backup` |
| Replace running binary | write next to it, then atomic rename | same | move the running exe to `.old`, rename the new one in; `.old` is deleted on the next start |
| Uninstall | removes the binary | same | renames the running exe, a detached `cmd` deletes it, and the install directory is removed from the user PATH |

`ghox` never edits shell start-up files (`.bashrc`, `.zshrc`, fish config);
on Linux and macOS put the binary in a directory that is already on `PATH`.
It honors `NO_COLOR`, `CLICOLOR=0` and `CLICOLOR_FORCE`.

## Testing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                                   # unit tests + tests/e2e.rs
cargo build --release && scripts/smoke.sh target/release/ghox   # smoke test, temporary HOME
GHOX_GO_BIN=/path/to/go/ghox cargo test      # also the differential tests
```

- **`tests/e2e.rs`** runs the built binary in a throw-away HOME for each test. It
  covers accounts, switching (SSH and token), SSH key generation and import, Git
  shortcuts with a local bare remote, health checks, the activity log, `dlx`
  against a local HTTP server, update and rollback against a mock release
  server (including a bad checksum), uninstall (dry run and real) and config
  migration. With `GHOX_GO_BIN` set, it also compares the Go and Rust binaries:
  stdout, stderr, exit codes and the files they write.
- **`scripts/differential/run.sh`** is a wider differential harness (188
  cases across `scripts/differential/*.txt`):
  `GHOX_GO_BIN=... scripts/differential/run.sh target/release/ghox < scripts/differential/cli-surface.txt`
- **`rust/app-cases/`** holds [rust-anything](https://rustanything.ai) recordings
  of the Go binary (54 trycmd cases). Replay them against a build with
  `rust-anything app replay . --build target/release/ghox`.

How the port was done and why: [`rust/DECISIONS.md`](rust/DECISIONS.md).
Which Go file maps to which Rust file: [`rust/MAP.md`](rust/MAP.md).

## Known differences

- **Interactive screens:** the selector, spinner and progress bar are drawn
  with crossterm instead of bubbletea. They look and behave the same, but the
  bytes sent to a terminal differ. Output that is not sent to a terminal is
  identical.
- **Windows PATH broadcast:** after a PATH change, the Go version broadcasts
  `WM_SETTINGCHANGE` through raw Win32 calls. The Rust version uses
  `#![forbid(unsafe_code)]`, so it asks PowerShell (`SetEnvironmentVariable`) to
  send that broadcast instead.
- **Unsigned binaries:** the macOS and Windows binaries are not code-signed or
  notarized. See the macOS note above; Windows SmartScreen may warn on first run.
- **`ghe` shim:** the Go repo's `ghe` binary only prints "ghe has been renamed
  to ghox". This port does not include it.
- **Malformed JSON:** for API replies that fail to parse in very rare ways,
  the error text may word the Go type names a little differently.

## License

MIT, like the original (see `LICENSE`). The shell completion scripts in
`src/cli/completions/` are the scripts generated by
[cobra](https://github.com/spf13/cobra) (Apache-2.0), reproduced so the
completions stay identical.
