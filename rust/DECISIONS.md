# Port decisions

The Go code being ported is ghox v0.2.0 (`/workspace/ghox`, Go 1.27, cobra
1.8, lipgloss 0.9.1). The method follows rustanything.ai: record what the whole
app does, port it while keeping its shape, and replay the recordings against
every build.

## Method

1. **Black-box recording first.** `rust-anything app record` ran the Go binary
   on 54 inputs and saved the results in `rust/app-cases/`.
   `rust-anything app replay` checks a build against them (54/54). The wider
   harness in `scripts/differential/` and the `differential_*` tests in
   `tests/e2e.rs` cover stateful flows the recorder can't express: accounts,
   repositories, credentials and the config bytes.
2. **Keep the original shape.** Each Go package became a Rust module with the
   same name (`internal/account` became `account`, `pkg/download` became
   `download`, and so on), and functions keep their Go names in snake_case. A
   reader can put the two side by side (`rust/MAP.md`).
3. **No unsafe code.** Both the library and the binary use
   `#![forbid(unsafe_code)]`.

## Decisions

- **A hand-written cobra/pflag-compatible CLI layer** (`src/cli`) instead of
  clap. Help text, usage lines, flag errors, "Did you mean" suggestions, the
  `help` and `completion` commands and the `__complete` protocol are all
  byte-identical to cobra. clap formats all of these differently. Parsing
  follows pflag: interspersed flags, `--`, `-abc` clusters, `-n=5`, Go's
  `strconv` integer and boolean syntax and Go's error texts.
- **The completion scripts are embedded,** exactly as cobra generated them. The
  no-descriptions variants come from substituting `__completeNoDesc` for
  `__complete`. That substitution gives cobra's own output for all four shells.
- **Go's JSON semantics** (`src/gojson.rs`, `config.rs`): the decoder
  validates the way Go does, matches keys case-insensitively, records the first
  type error in Go 1.27's wording (`Go struct field AppConfig.accounts.0.name`),
  and replaces lone UTF-16 surrogates. The encoder produces MarshalIndent
  output with HTML escaping.
- **Go error strings are kept wherever a user can see them:** `os` path errors
  (`open <path>: no such file or directory`), `os/exec` exit errors, and
  `net/http` transport errors (`Get "URL": dial tcp ADDR: connect: connection
  refused`).
- **Paths follow Go's `path/filepath`** (`src/gopath.rs`), so `Clean`, `Base`
  and `Join` treat edge cases the same way. One example is the base-name
  reduction that keeps `ssh import` inside `~/.ssh`.
- **The lipgloss subset** in `src/ui/style.rs`: color-profile detection,
  per-line styling, padding multi-line blocks to the widest line and keeping
  `\r`. These match lipgloss 0.9.1, so non-terminal output is identical.
- **ureq 2 (rustls) for HTTP.** It is synchronous like the Go code, has no
  async runtime, honors proxy variables and follows up to 10 redirects, the
  same limit as Go.
- **`GHOX_GITHUB_API`** is honored by `update` (as in Go) and also by `dlx
  dir` and `dlx release`. This addition makes those features testable
  offline.
- **Windows PATH broadcast:** Go calls `SendMessageTimeout` through syscall.
  Doing the same from Rust needs FFI (`unsafe`), so the port runs PowerShell
  `[Environment]::SetEnvironmentVariable`, which sends the same broadcast.
- **The `ghe` rename shim was not ported.**

## Platform hardening (v0.2.1)

- **Windows verbatim paths:** `std::fs::canonicalize` returns `\\?\C:\...`. Go's
  `filepath.EvalSymlinks` does not, and every path helper here follows Go, so
  `platform::resolve_symlinks` strips the prefix. `gopath` also learned Go's UNC
  volume rule (`\\host\share`) so such paths are never collapsed.
- **Colors:** `detect_profile` is termenv 0.15's rule set (`NO_COLOR`,
  `CLICOLOR`, `CLICOLOR_FORCE`, `TERM`/`COLORTERM`), checked against the Go
  binary in a pty. Intentional deviation: on Windows a console that rejects
  virtual-terminal processing is treated as plain text.
- **`~/.ssh/config`:** edited as lossless text (invalid bytes round-trip through
  private-use characters), CRLF and BOM restored on save, written atomically at
  the symlink target. The Go version rewrites the file with `os.WriteFile`
  and would turn CRLF files into mixed ones; this is an intentional
  improvement, and the bytes of an LF/UTF-8 file are identical to Go's.
- **Windows file names in `dlx`:** forbidden characters and device names are
  replaced; Unix names are untouched (Go parity).
- **No `unsafe` was needed.** `#![forbid(unsafe_code)]` stays.
- **No shell rc editing:** the Go installer does not touch `.bashrc`/`.zshrc`, so
  neither does the port's uninstall; only the Windows user PATH is edited.
- **Version:** the crate has its own patch version (v0.2.1); `ghox version` prints
  it. The differential tests mask `ghox v0.2.x` so the Go v0.2.0 output still
  compares equal.

## Verification status

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and
  `cargo test` all pass: 55 unit tests and 19 end-to-end tests, including the
  Go differential tests.
- `rust-anything app replay`: 54/54.
- `scripts/differential`: 188/188 against the Go binary.
- Windows: CI builds and tests natively on windows-latest and windows-11-arm;
  locally the code is cross-checked with the `x86_64-pc-windows-gnu` target and
  run under Wine.
