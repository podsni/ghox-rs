# Go → Rust map

| Go (ghox v0.2.0) | Rust |
| --- | --- |
| `cmd/ghox/main.go` | `src/main.rs` |
| `cmd/ghox/commands/root.go` | `src/commands/mod.rs` (command tree, `execute`, exit status, clone shortcut, Ctrl+C) |
| `cmd/ghox/commands/helpers.go` | `src/commands/helpers.rs` (+ `show_failure`, `load_config_or_exit` in `mod.rs`) |
| `cmd/ghox/commands/account.go`, `account_helpers.go` | `src/commands/account.rs`, `account_helpers.rs` |
| `cmd/ghox/commands/{clone,interactive,health,ssh,dlx,git_shortcuts,update,uninstall,version}.go` | `src/commands/<same>.rs` |
| cobra / pflag | `src/cli/mod.rs`, `src/cli/goparse.rs`, `src/cli/completions/*.txt` |
| `internal/account/*` | `src/account/{mod,detect,health,platforms,validator}.rs` |
| `internal/config/*` | `src/config.rs` (+ `src/gojson.rs` for encoding/json semantics) |
| `internal/git/*` | `src/git/{mod,remote,clone}.rs` |
| `internal/platform/*` | `src/platform.rs` (+ `src/gopath.rs` for path/filepath) |
| `internal/shell/shell.go` | `src/shell.rs` |
| `internal/ssh/*` | `src/ssh/{mod,config}.rs` |
| `internal/ui/*` (lipgloss, bubbletea) | `src/ui/{mod,style,selector,spinner,table}.rs` |
| `internal/uninstall/*` | `src/uninstall.rs` (Windows parts under `cfg(windows)`) |
| `internal/update/*` | `src/update/{mod,version,platform,checksum,github,binary,permissions}.rs` |
| `pkg/download/*` | `src/download/{mod,git,mime}.rs` |
| `net/http` client behavior | `src/http.rs` |
| `cmd/ghe` | not ported (rename notice only) |
