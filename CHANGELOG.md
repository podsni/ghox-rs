# Changelog

## v0.2.1

Platform hardening: Windows, Linux and macOS.

### Fixed

- **Windows: `ghox update` and `ghox uninstall` failed to find their own install
  directory.** Windows hands back the running exe as `\\?\C:\...`, and the path
  helpers turned that into a broken path, so the write check reported "permission
  denied" and the deferred self-delete never matched. Such paths are now plain
  `C:\...` paths, and Go-style UNC paths (`\\server\share`) are understood.
- **Colors ignored `NO_COLOR`, `CLICOLOR=0`, `CLICOLOR_FORCE` and unknown `TERM`
  values** (all Windows, Linux and macOS terminals). They now follow the same
  rules as the Go version: `NO_COLOR` or `CLICOLOR=0` give plain text,
  `CLICOLOR_FORCE` forces colors into pipes, and an empty or unknown `TERM` means
  no colors. A Windows console that cannot process escape codes gets plain text.
- **`~/.ssh/config` edits could damage the file.** Bytes that are not valid UTF-8
  (an old Latin-1 comment) were replaced with `U+FFFD`; a CRLF file (written on
  Windows) ended up with mixed line endings; a symlinked config (dotfile managers) was replaced by a plain file; and an
  interruption while writing could leave a truncated file. The file is now
  edited losslessly, keeps its CRLF/BOM and permissions, is written through a
  temporary file, and a symlink is edited at its target.
- **Windows: `ghox uninstall` could not remove itself** when started through an 8.3 short
  path (`C:\Users\RUNNER~1\...`): the self-delete logic compared the short and the long
  spelling of the same file and gave up with "permission denied". Both paths are
  resolved before they are compared.
- **Windows: `ghox uninstall --dry-run` reported a PATH entry** when the install
  directory was only a prefix of another entry (`C:\bin` vs `C:\bin2`).
- **Windows: `dlx` could not save files** whose server-provided name had
  characters Windows forbids (`: * ? " < > |`), a trailing dot, or a device name
  (`CON`, `nul.txt`). Those names are now made safe on Windows only.
- **Config saves retry on Windows** when a virus scanner or indexer briefly holds
  the target file.
- **Shell completions with CRLF**: building from a checkout with
  `core.autocrlf=true` embedded CRLF into `ghox completion bash`, which bash
  cannot source. A `.gitattributes` keeps LF, and the scripts are normalised at
  run time.
- `ghox version`, and the test-suite, now follow the crate version instead of a
  hard-coded one.

### Added

- Release assets for **linux-arm64** (`ghox-linux-arm64.tar.gz`) and
  **windows-arm64** (`ghox-windows-arm64.zip`); `ghox update` already knew
  these names.
- CI on six native runners: Linux amd64/arm64, Windows amd64/arm64, macOS
  Apple Silicon and macOS Intel. Each runs fmt, clippy (`-D warnings`), unit and
  end-to-end tests, builds the release binary and runs `scripts/smoke.sh`
  (accounts, switch, SSH keys, git shortcuts, `dlx`, uninstall) with a temporary
  home. A separate job checks the minimum Rust version (1.85).
- The update/rollback and uninstall end-to-end tests now run on Windows too
  (zip archives, the `.old`/`.uninstall` renames, `%APPDATA%` backups).
- Release builds run the same smoke test before packaging.

## v0.2.0

First release of the Rust port of ghox v0.2.0.
