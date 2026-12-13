//! End-to-end tests: the real binary in isolated HOME directories.
//!
//! Network-facing features run against a local HTTP server; nothing here
//! talks to the internet. Set `GHOX_GO_BIN` to the Go ghox binary to also run
//! the differential tests (identical stdout, stderr, exit code and files).

mod common;

use common::*;

// ---- CLI surface ------------------------------------------------------------------

#[test]
fn version_and_help() {
    let s = Sandbox::new();
    let out = s.ghox(&["--version"]);
    assert_eq!((out.code, out.stdout.as_str()), (0, "ghox v0.2.0\n"));
    let out = s.ghox(&["version"]);
    assert!(out.stdout.starts_with("ghox v0.2.0\n"));
    let out = s.ghox(&["--help"]);
    assert_eq!(out.code, 0);
    assert!(out
        .stdout
        .contains("Usage:\n  ghox [flags]\n  ghox [command]\n"));
    for cmd in [
        "switch",
        "dlx",
        "update",
        "uninstall",
        "shove",
        "completion",
    ] {
        assert!(
            out.stdout.contains(&format!("\n  {cmd} ")),
            "help lists {cmd}"
        );
    }
}

#[test]
fn usage_errors_exit_1() {
    let s = Sandbox::new();
    let out = s.ghox(&["swich"]);
    assert_eq!(out.code, 1);
    assert!(out
        .stdout
        .contains("unknown command \"swich\" for \"ghox\""));
    assert!(out.stdout.contains("Did you mean this?") && out.stdout.contains("    switch"));
    let out = s.ghox(&["gco"]);
    assert_eq!(out.code, 1);
    assert!(out
        .stderr
        .starts_with("Usage:\n  ghox gco [branch] [flags]"));
    assert!(out.stdout.contains("accepts 1 arg(s), received 0"));
    let out = s.ghox(&["dlx", "dir", "-n", "abc", "x"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("invalid argument \"abc\" for \"-n, --depth\" flag: strconv.ParseInt: parsing \"abc\": invalid syntax"));
    let out = s.ghox(&["switch", "-m", "bad", "x"]);
    assert_eq!(out.code, 1);
    assert!(out
        .stdout
        .contains("Invalid --method \"bad\" (use ssh or token)"));
}

#[test]
fn completion_scripts() {
    let s = Sandbox::new();
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let out = s.ghox(&["completion", shell]);
        assert_eq!(out.code, 0, "{shell}");
        assert!(out.stdout.contains("__complete"), "{shell}");
        let nodesc = s.ghox(&["completion", shell, "--no-descriptions"]);
        assert!(nodesc.stdout.contains("__completeNoDesc"), "{shell}");
    }
    let out = s.ghox(&["__complete", "sw"]);
    assert_eq!(
        out.stdout,
        "switch\tSwitch this repository to an account\n:4\n"
    );
    assert_eq!(
        out.stderr,
        "Completion ended with directive: ShellCompDirectiveNoFileComp\n"
    );
}

// ---- accounts -------------------------------------------------------------------

#[test]
fn list_and_status() {
    let s = Sandbox::new();
    let out = s.ghox(&["list"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains("No accounts configured"));
    s.accounts_fixture();
    let out = s.ghox(&["list"]);
    assert!(out.stdout.contains("Total accounts: 3"), "{}", out.stdout);
    let out = s.ghox(&["status"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("Not in a git repository"));
    s.init_repo("git@github.com:acme/app.git");
    let out = s.ghox(&["status"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains("acme/app"));
    assert!(out.stdout.contains("work"), "{}", out.stdout);
}

#[test]
fn switch_ssh_configures_repo_only() {
    let s = Sandbox::new();
    s.accounts_fixture();
    s.init_repo("https://github.com/acme/app.git");
    let out = s.ghox(&["switch", "work"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("Switched to account: work (ssh)"));
    let ssh_cmd = s.git(&["config", "--local", "core.sshCommand"]);
    assert!(
        ssh_cmd.contains("id_work") && ssh_cmd.contains("IdentitiesOnly=yes"),
        "{ssh_cmd}"
    );
    assert!(s
        .git(&["remote", "get-url", "origin"])
        .ends_with("acme/app.git"));
    assert!(s.git(&["remote", "get-url", "origin"]).starts_with("git@"));
    assert_eq!(s.git(&["config", "--local", "user.email"]), "work@corp.com");
    // nothing global
    assert!(!s.path(".gitconfig").exists() || !s.read(".gitconfig").contains("work@corp.com"));
    let log = &s.config()["activityLog"];
    assert_eq!(log[0]["action"], "switch");
    assert_eq!(log[0]["method"], "ssh");
}

#[test]
fn switch_token_stores_private_credentials() {
    let s = Sandbox::new();
    s.accounts_fixture();
    s.init_repo("git@github.com:acme/app.git");
    let out = s.ghox(&["switch", "personal"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("(token)"));
    assert_eq!(
        s.git(&["remote", "get-url", "origin"]),
        "https://github.com/acme/app.git"
    );
    let creds = s.read(".git-credentials");
    assert!(
        creds.contains("https://meuser:tok456@github.com"),
        "{creds}"
    );
    #[cfg(unix)]
    assert_eq!(mode(&s.path(".git-credentials")), 0o600);
    assert_eq!(s.git(&["config", "--local", "user.name"]), "Me");
    // removing the account removes its stored token
    let out = s.ghox(&["remove", "Personal", "--yes"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!s.read(".git-credentials").contains("meuser"));
    assert_eq!(s.config()["accounts"].as_array().unwrap().len(), 2);
}

#[test]
fn switch_guards() {
    let s = Sandbox::new();
    s.accounts_fixture();
    s.init_repo("git@github.com:acme/app.git");
    let out = s.ghox(&["switch", "nobody"]);
    assert_eq!(
        (out.code, out.stdout.trim_end()),
        (1, "✗ Account 'nobody' not found")
    );
    let out = s.ghox(&["switch", "Personal", "-m", "ssh"]);
    assert!(out.stdout.contains("has no SSH key configured"));
    let out = s.ghox(&["switch", "lab"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("use --force"));
    let out = s.ghox(&["switch", "lab", "--force", "-m", "token"]);
    assert_eq!(out.code, 0, "{}", out.all());
    // HTTPS remotes drop the SSH port, as in the Go original
    assert_eq!(
        s.git(&["remote", "get-url", "origin"]),
        "https://127.0.0.1/acme/app.git"
    );
    let out = s.ghox(&["remove", "work"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("pass --yes"));
}

#[test]
fn edit_renames_and_validates() {
    let s = Sandbox::new();
    s.accounts_fixture();
    let out = s.ghox_stdin(&["edit", "work"], "work2\n\n\n\nnewuser\n\n");
    assert_eq!(out.code, 0, "{}", out.all());
    let cfg = s.config();
    assert_eq!(cfg["accounts"][0]["name"], "work2");
    assert_eq!(cfg["accounts"][0]["token"]["username"], "newuser");
    assert_eq!(cfg["accounts"][0]["token"]["token"], "tok123");
    let out = s.ghox_stdin(&["edit", "lab"], "\n\n\nbad host!\n");
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("Invalid domain"));
}

#[test]
fn corrupt_config_is_never_overwritten() {
    let s = Sandbox::new();
    s.write(".config/ghox/config.json", "{oops");
    let out = s.ghox(&["add"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("is not a valid ghox config"));
    assert_eq!(s.read(".config/ghox/config.json"), "{oops");
}

#[test]
fn legacy_config_is_migrated() {
    let s = Sandbox::new();
    s.write(
        ".config/ghe/config.json",
        r#"{"accounts":[{"name":"legacy","gitEmail":"l@x"}]}"#,
    );
    let out = s.ghox(&["list"]);
    assert!(out.stdout.contains("legacy"), "{}", out.all());
    assert!(s.read(".config/ghox/config.json").contains("\"legacy\""));
    #[cfg(unix)]
    assert_eq!(mode(&s.path(".config/ghox/config.json")), 0o600);
}

#[test]
fn activity_log_and_health() {
    let s = Sandbox::new();
    let out = s.ghox(&["log"]);
    assert!(out.stdout.contains("No activity logged yet"));
    s.accounts_fixture();
    s.init_repo("git@github.com:acme/app.git");
    s.ghox(&["switch", "work"]);
    let out = s.ghox(&["log"]);
    assert!(out.stdout.contains("switch work"), "{}", out.stdout);
    // only the unreachable account, so no real network
    s.write(
        ".config/ghox/config.json",
        r#"{"accounts":[{"name":"lab","platform":{"type":"gitlab","domain":"127.0.0.1:1"},"token":{"username":"u","token":"t"}}]}"#,
    );
    let out = s.ghox(&["health"]);
    assert_eq!(out.code, 1);
    assert!(
        out.stdout.contains("Token: network error"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains("Errors: 1"));
    let cfg = s.config();
    assert_eq!(cfg["healthChecks"][0]["tokenValid"], false);
    assert!(cfg["lastHealthCheck"].as_str().unwrap().ends_with('Z'));
}

// ---- SSH ----------------------------------------------------------------------------

#[test]
fn ssh_generate_import_and_global_config() {
    let s = Sandbox::new();
    s.accounts_fixture();
    let out = s.ghox_stdin(&["ssh", "generate", "Personal"], "\n");
    assert_eq!(out.code, 0, "{}", out.all());
    let key = s.path(".ssh/id_ed25519_Personal");
    assert!(key.exists() && s.path(".ssh/id_ed25519_Personal.pub").exists());
    #[cfg(unix)]
    assert_eq!(mode(&key), 0o600);
    assert!(out.stdout.contains("ssh-ed25519 "));
    assert_eq!(
        s.config()["accounts"][1]["ssh"]["keyPath"],
        "~/.ssh/id_ed25519_Personal"
    );
    // refuses to overwrite
    let out = s.ghox(&["ssh", "generate", "work"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("already exists"));

    let src = s.path("srckey");
    std::fs::copy(s.path(".ssh/id_work"), &src).unwrap();
    let out = s.ghox_stdin(
        &["ssh", "import", "Personal", src.to_str().unwrap()],
        "../../evil\ny\nn\n",
    );
    assert_eq!(out.code, 0, "{}", out.all());
    // the file name is reduced to its base name: it lands inside ~/.ssh
    assert!(s.path(".ssh/evil").exists());
    #[cfg(unix)]
    assert_eq!(mode(&s.path(".ssh/evil")), 0o600);
    let ssh_config = s.read(".ssh/config");
    assert!(
        ssh_config.contains("Host github.com") && ssh_config.contains("~/.ssh/evil"),
        "{ssh_config}"
    );
    let out = s.ghox(&["ssh", "list"]);
    assert!(out.stdout.contains("id_work") && out.stdout.contains("evil"));
}

// ---- git shortcuts -------------------------------------------------------------

#[test]
fn git_shortcuts_and_shove() {
    let s = Sandbox::new();
    let bare = s.path("remote.git");
    s.git_in(s.home(), &["init", "-q", "--bare", bare.to_str().unwrap()]);
    s.init_repo(bare.to_str().unwrap());
    let out = s.ghox(&["gs"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains("On branch main"));
    // git's own exit status comes through
    let out = s.ghox(&["gco", "does-not-exist"]);
    assert_eq!(out.code, 1);
    s.write("repo/file.txt", "hello");
    let out = s.ghox(&["shovenc", "add", "file"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("Pushed successfully"));
    assert_eq!(
        s.git_in(&bare, &["log", "--format=%s", "-1", "main"]),
        "add file"
    );
    let out = s.ghox(&["shovenc", "again"]);
    assert!(
        out.stdout.contains("Nothing new to commit"),
        "{}",
        out.stdout
    );
    let out = s.ghox(&["setname", "Hendra", "B"]);
    assert_eq!(out.code, 0);
    assert_eq!(s.git(&["config", "--global", "user.name"]), "Hendra B");
}

// ---- dlx ------------------------------------------------------------------------------

#[test]
fn dlx_downloads_over_http() {
    let s = Sandbox::new();
    let srv = Server::start();
    srv.route("/files/data.bin", Route::ok(vec![7u8; 5000]));
    srv.route(
        "/dl",
        Route::ok("pdf!").header("Content-Disposition", "attachment; filename=\"report.pdf\""),
    );
    srv.route("/go", Route::redirect("/files/data.bin"));
    srv.route("/missing", Route::status(404));

    let out = s.ghox(&["dlx", &srv.url("/files/data.bin"), "-d", "out"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(
        std::fs::read(s.path("repo/out/data.bin")).unwrap(),
        vec![7u8; 5000]
    );
    #[cfg(unix)]
    assert_eq!(mode(&s.path("repo/out/data.bin")), 0o644);

    let out = s.ghox(&["dlx", &srv.url("/dl?id=1")]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(s.read("repo/report.pdf"), "pdf!");

    let out = s.ghox(&["dlx", &srv.url("/go"), "-o", "renamed.bin"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(
        std::fs::read(s.path("repo/renamed.bin")).unwrap().len(),
        5000
    );

    // no overwrite without -w
    let out = s.ghox(&["dlx", &srv.url("/dl"), "-o", "renamed.bin"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("already exists"));
    let out = s.ghox(&["dlx", &srv.url("/dl"), "-o", "renamed.bin", "-w"]);
    assert_eq!(out.code, 0);
    assert_eq!(s.read("repo/renamed.bin"), "pdf!");

    let out = s.ghox(&["dlx", &srv.url("/missing")]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("404"), "{}", out.stdout);
    assert!(!s.path("repo/missing").exists());

    s.write(
        "repo/urls.txt",
        &format!(
            "# list\n\n{}\n  {}  \n",
            srv.url("/files/data.bin"),
            srv.url("/dl")
        ),
    );
    let out = s.ghox(&["dlx", "list", "urls.txt", "-d", "batch"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(s.path("repo/batch/data.bin").exists() && s.path("repo/batch/report.pdf").exists());

    let out = s.ghox(&["dlx", "ftp://example.com/x"]);
    assert_eq!(out.code, 1);
    assert!(out
        .stdout
        .contains("only http:// and https:// URLs are supported"));
}

#[test]
fn dlx_release_against_mock_api() {
    let mut s = Sandbox::new();
    let srv = Server::start();
    s.set_env("GHOX_GITHUB_API", &srv.base);
    let release = format!(
        r#"{{"tag_name":"v1.2.3","name":"v1.2.3","assets":[{{"name":"tool-linux.tar.gz","size":4,"browser_download_url":"{}"}},{{"name":"tool-mac.zip","size":2048,"browser_download_url":"{}"}}]}}"#,
        srv.url("/a/linux"),
        srv.url("/a/mac")
    );
    srv.route("/repos/acme/tool/releases/latest", Route::ok(release));
    srv.route("/a/linux", Route::ok("tgz!"));
    let out = s.ghox(&["dlx", "release", "https://github.com/acme/tool", "--list"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("tool-linux.tar.gz") && out.stdout.contains("tool-mac.zip"));
    let out = s.ghox(&[
        "dlx",
        "release",
        "https://github.com/acme/tool",
        "-a",
        "linux",
        "-d",
        "rel",
    ]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(s.read("repo/rel/tool-linux.tar.gz"), "tgz!");
}

// ---- update / rollback ------------------------------------------------------------

#[cfg(unix)]
fn tar_gz(name: &str, data: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder.append_data(&mut header, name, data).unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

#[cfg(unix)]
fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}

#[cfg(unix)]
#[test]
fn update_and_rollback_against_mock_release() {
    let mut s = Sandbox::new();
    let srv = Server::start();
    s.set_env("GHOX_GITHUB_API", &srv.base);
    let bindir = s.path("bin");
    std::fs::create_dir_all(&bindir).unwrap();
    let installed = bindir.join("ghox");
    std::fs::copy(BIN, &installed).unwrap();
    let original = std::fs::read(&installed).unwrap();
    let installed_str = installed.to_str().unwrap().to_string();

    // a "new" binary: the same program with a marker appended
    let mut newer = original.clone();
    newer.extend_from_slice(b"\nNEW-RELEASE-MARKER");
    let asset = ghox::update::platform::get_current_asset_name();
    let archive = tar_gz("ghox", &newer);
    let release = |tag: &str| {
        format!(
            r#"{{"tag_name":"{tag}","name":"{tag}","body":"notes","published_at":"2026-12-01T00:00:00Z","assets":[{{"name":"{asset}","size":{},"browser_download_url":"{}"}},{{"name":"checksums.txt","size":10,"browser_download_url":"{}"}}]}}"#,
            archive.len(),
            srv.url("/dl/archive"),
            srv.url("/dl/checksums.txt")
        )
    };
    srv.route(
        "/repos/podsni/ghox/releases/latest",
        Route::ok(release("v0.2.0")),
    );
    srv.route("/dl/archive", Route::ok(archive.clone()));
    srv.route(
        "/dl/checksums.txt",
        Route::ok(format!("{}  {asset}\n", sha256_hex(&archive))),
    );

    let out = s.ghox_in(&s.repo(), &["update"], "");
    let out2 = s.run_bin(&installed_str, &s.repo(), &["update"], "");
    assert_eq!(out.code, 0);
    assert!(
        out2.stdout
            .contains("already running the latest version (v0.2.0)"),
        "{}",
        out2.all()
    );

    srv.route(
        "/repos/podsni/ghox/releases/latest",
        Route::ok(release("v9.9.9")),
    );
    srv.route(
        "/repos/podsni/ghox/releases",
        Route::ok(format!("[{}]", release("v9.9.9"))),
    );
    let out = s.run_bin(
        &installed_str,
        &s.repo(),
        &["update", "--check", "--changelog"],
        "",
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout.contains("Latest version:  v9.9.9") && out.stdout.contains("## v9.9.9 (v9.9.9)"),
        "{}",
        out.stdout
    );
    assert_eq!(std::fs::read(&installed).unwrap(), original);

    let out = s.run_bin(&installed_str, &s.repo(), &["update"], "n\n");
    assert!(out.stdout.contains("Update cancelled"));

    let out = s.run_bin(&installed_str, &s.repo(), &["update", "--yes"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("Successfully updated to v9.9.9!"));
    assert_eq!(std::fs::read(&installed).unwrap(), newer);
    assert_eq!(mode(&installed) & 0o111, 0o111);
    assert_eq!(
        std::fs::read(s.path(".ghox/backup/ghox.backup")).unwrap(),
        original
    );

    let out = s.run_bin(
        &installed_str,
        &s.repo(),
        &["update", "--rollback", "-y"],
        "",
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("Successfully rolled back"));
    assert_eq!(std::fs::read(&installed).unwrap(), original);

    // a tampered archive is rejected and the binary is left alone
    srv.route(
        "/dl/checksums.txt",
        Route::ok(format!("{}  {asset}\n", "0".repeat(64))),
    );
    let out = s.run_bin(&installed_str, &s.repo(), &["update", "-y"], "");
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("checksum"), "{}", out.stdout);
    assert_eq!(std::fs::read(&installed).unwrap(), original);

    // no release for this platform
    srv.route(
        "/repos/podsni/ghox/releases/latest",
        Route::ok(r#"{"tag_name":"v9.9.9","assets":[{"name":"ghox-plan9-mips.tar.gz","browser_download_url":"x"}]}"#),
    );
    let out = s.run_bin(&installed_str, &s.repo(), &["update", "-y"], "");
    assert_eq!(out.code, 1);
    assert!(
        out.stdout
            .contains("no compatible asset found for this platform"),
        "{}",
        out.stdout
    );

    // our repo has no releases and neither has the legacy one
    srv.route("/repos/podsni/ghox/releases/latest", Route::status(404));
    let out = s.run_bin(&installed_str, &s.repo(), &["update"], "");
    assert_eq!(out.code, 1);
    assert!(
        srv.hits
            .lock()
            .unwrap()
            .iter()
            .any(|h| h.contains("dwirx/ghex")),
        "legacy fallback"
    );
}

// ---- uninstall ---------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn uninstall_dry_run_then_real() {
    let s = Sandbox::new();
    s.accounts_fixture();
    let bindir = s.path("bin");
    std::fs::create_dir_all(&bindir).unwrap();
    let installed = bindir.join("ghox");
    std::fs::copy(BIN, &installed).unwrap();
    // uninstall resolves symlinks (macOS: /var -> /private/var), so compare that path
    let resolved = std::fs::canonicalize(&installed).unwrap();
    let bin = resolved.to_str().unwrap();

    let out = s.run_bin(bin, &s.repo(), &["uninstall", "--dry-run"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains(&format!("Binary: {bin}")));
    assert!(out.stdout.contains("Dry run mode"));
    assert!(installed.exists());

    let out = s.run_bin(bin, &s.repo(), &["uninstall"], "n\n");
    assert!(out.stdout.contains("Uninstallation cancelled"));
    assert!(installed.exists());

    let out = s.run_bin(bin, &s.repo(), &["uninstall", "--force"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!installed.exists());
    assert!(
        s.path(".config/ghox/config.json").exists(),
        "--force alone keeps the config"
    );

    std::fs::copy(BIN, &installed).unwrap();
    let out = s.run_bin(bin, &s.repo(), &["uninstall", "--force", "--purge"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!installed.exists());
    assert!(!s.path(".config/ghox").exists());
}

// ---- differential against the Go original ---------------------------------------

/// Masks values that legitimately differ between runs.
fn normalize(s: &Sandbox, text: &str) -> String {
    let home = s.home().to_string_lossy().to_string();
    let re = regex::Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ").unwrap();
    re.replace_all(&text.replace(&home, "<HOME>"), "<TS>")
        .into_owned()
}

#[test]
fn differential_cli_output() {
    let Some(go) = go_bin() else {
        eprintln!("GHOX_GO_BIN not set; skipping differential test");
        return;
    };
    let cases: &[&[&str]] = &[
        &["--help"],
        &["help", "dlx", "dir"],
        &["help", "foo"],
        &["foo"],
        &["swich"],
        &["--badflag"],
        &["gco"],
        &["gco", "-h"],
        &["dlx", "dir", "--depth"],
        &["switch", "a", "b"],
        &["completion", "bash"],
        &["completion", "zsh", "--no-descriptions"],
        &["completion", "fish"],
        &["completion", "powershell"],
        &["__complete", ""],
        &["__complete", "dlx", "dir", "-"],
        &["__complete", "switch", "--method="],
        &["list"],
        &["status"],
        &["log"],
        &["health"],
        &["remove", "x"],
        &["ssh", "list"],
        &["test", "x"],
        &["dlx", "ftp://x"],
        &["dlx", "https:///nohost"],
        &["dlx", "list", "/nonexistent"],
        &["dlx", "https://127.0.0.1:1/f"],
        &["update", "--rollback"],
        &["-hv"],
        &["help", "help"],
    ];
    for args in cases {
        for fixture in [false, true] {
            let a = Sandbox::new();
            let b = Sandbox::new();
            if fixture {
                for x in [&a, &b] {
                    x.accounts_fixture();
                    x.init_repo("git@github.com:acme/app.git");
                }
            }
            let ga = a.run_bin(&go, &a.repo(), args, "");
            let rb = b.ghox(args);
            assert_eq!(
                (
                    ga.code,
                    normalize(&a, &ga.stdout),
                    normalize(&a, &ga.stderr)
                ),
                (
                    rb.code,
                    normalize(&b, &rb.stdout),
                    normalize(&b, &rb.stderr)
                ),
                "ghox {args:?} (fixture: {fixture})"
            );
        }
    }
}

#[test]
fn differential_config_files_are_byte_compatible() {
    let Some(go) = go_bin() else {
        eprintln!("GHOX_GO_BIN not set; skipping differential test");
        return;
    };
    let flows: &[&[&[&str]]] = &[
        &[&["switch", "work"]],
        &[&["switch", "work", "-m", "token"], &["switch", "Personal"]],
        &[&["remove", "lab", "-y"], &["health"]],
    ];
    for flow in flows {
        let a = Sandbox::new();
        let b = Sandbox::new();
        for x in [&a, &b] {
            x.accounts_fixture();
            x.init_repo("git@github.com:acme/app.git");
        }
        for args in flow.iter() {
            let ga = a.run_bin(&go, &a.repo(), args, "");
            let rb = b.ghox(args);
            assert_eq!(
                (ga.code, normalize(&a, &ga.stdout)),
                (rb.code, normalize(&b, &rb.stdout)),
                "{args:?}"
            );
        }
        for file in [
            ".config/ghox/config.json",
            ".git-credentials",
            "repo/.git/config",
        ] {
            assert_eq!(
                normalize(&a, &a.read(file)),
                normalize(&b, &b.read(file)),
                "{file} after {flow:?}"
            );
        }
        // and each implementation reads the other's file
        std::fs::copy(
            a.path(".config/ghox/config.json"),
            b.path(".config/ghox/config.json"),
        )
        .unwrap();
        let rb = b.ghox(&["list"]);
        let ga = a.run_bin(&go, &a.repo(), &["list"], "");
        assert_eq!(normalize(&a, &ga.stdout), normalize(&b, &rb.stdout));
    }
}
