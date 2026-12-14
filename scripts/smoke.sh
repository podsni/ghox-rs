#!/usr/bin/env bash
# End-to-end smoke test of a built ghox binary in a throw-away home directory.
# usage: scripts/smoke.sh path/to/ghox[.exe]
# Works on Linux, macOS and Windows (Git Bash). Needs git, ssh-keygen and python.
set -euo pipefail

bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
root="$(mktemp -d)"
trap 'rm -rf "$root" 2>/dev/null || true' EXIT

# Native (Windows) path of a POSIX-style path; identity elsewhere.
native() { if command -v cygpath > /dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

export HOME="$root/home"
mkdir -p "$HOME/.ssh" "$root/bin"
export USERPROFILE="$(native "$HOME")"
export APPDATA="$(native "$HOME/AppData/Roaming")"
export LOCALAPPDATA="$(native "$HOME/AppData/Local")"
export GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
unset XDG_CONFIG_HOME NO_COLOR CLICOLOR CLICOLOR_FORCE GHOX_GITHUB_API

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) cfgdir="$HOME/AppData/Roaming/ghox" ;;
  *) cfgdir="$HOME/.config/ghox" ;;
esac

step=0
check() { # check <description> <expected substring> <command...>
  local what="$1" want="$2"; shift 2
  step=$((step + 1))
  local out rc=0
  out="$("$@" 2>&1 < /dev/null)" || rc=$?
  if [[ "$out" != *"$want"* ]]; then
    echo "FAIL [$step] $what: expected to find '$want' (exit $rc)" >&2
    echo "$out" >&2
    exit 1
  fi
  echo "ok   [$step] $what"
}

check "version" "ghox v" "$bin" version
check "help" "Usage" "$bin" --help
for sh in bash zsh fish powershell; do
  check "completion $sh" "ghox" "$bin" completion "$sh"
done
check "list without accounts" "No accounts configured" "$bin" list

mkdir -p "$cfgdir"
ssh-keygen -q -t ed25519 -N "" -C work -f "$HOME/.ssh/id_work"
cat > "$cfgdir/config.json" <<'JSON'
{
  "accounts": [
    {"name":"work","gitUserName":"Work User","gitEmail":"work@corp.com","ssh":{"keyPath":"~/.ssh/id_work","hostAlias":"github-work"},"token":{"username":"workuser","token":"tok123"}},
    {"name":"Personal","gitUserName":"Me","gitEmail":"me@home.com","token":{"username":"meuser","token":"tok456"}}
  ]
}
JSON
check "list" "Total accounts: 2" "$bin" list

repo="$root/repo"
mkdir -p "$repo" && cd "$repo"
git init -q -b main .
git remote add origin https://github.com/acme/app.git
check "switch (ssh)" "Switched to account: work (ssh)" "$bin" switch work
check "repo email" "work@corp.com" git config --local user.email
check "repo ssh command" "id_work" git config --local core.sshCommand
check "switch (token)" "(token)" "$bin" switch personal
check "stored credentials" "meuser" cat "$HOME/.git-credentials"
check "status" "acme/app" "$bin" status

check "ssh generate" "ssh-ed25519 " "$bin" ssh generate Personal < /dev/null
test -f "$HOME/.ssh/id_ed25519_Personal" || { echo "FAIL: key was not created" >&2; exit 1; }
check "ssh list" "id_work" "$bin" ssh list
check "git status shortcut" "On branch main" "$bin" gs

# download from a local web server
py="$(command -v python3 || command -v python)"
mkdir -p "$root/www" && echo "hello ghox" > "$root/www/hello.txt"
(cd "$root/www" && exec "$py" -m http.server 18765 --bind 127.0.0.1 > /dev/null 2>&1) &
server=$!
trap 'kill $server 2>/dev/null || true; rm -rf "$root" 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do
  (exec 3<> /dev/tcp/127.0.0.1/18765) 2> /dev/null && break
  sleep 0.2
done
sleep 1
check "dlx" "Downloaded" "$bin" dlx "http://127.0.0.1:18765/hello.txt" -o "$root/got.txt"
grep -q "hello ghox" "$root/got.txt" || { echo "FAIL: downloaded file differs" >&2; exit 1; }

# the self-update check must fail cleanly (no network), never crash
GHOX_GITHUB_API="http://127.0.0.1:1" "$bin" update --check > "$root/update.out" 2>&1 < /dev/null || true
grep -qi "panicked" "$root/update.out" && { echo "FAIL: update panicked" >&2; cat "$root/update.out" >&2; exit 1; }

# uninstall a copy of the binary
exe="$root/bin/ghox"; [[ "$bin" == *.exe ]] && exe="$exe.exe"
cp "$bin" "$exe"
check "uninstall dry run" "Dry run mode" "$exe" uninstall --dry-run
"$exe" uninstall --force --purge < /dev/null > "$root/uninstall.out" 2>&1 || { cat "$root/uninstall.out" >&2; exit 1; }
[[ ! -e "$exe" ]] || { echo "FAIL: binary still present after uninstall" >&2; exit 1; }
[[ ! -e "$cfgdir" ]] || { echo "FAIL: config still present after --purge" >&2; exit 1; }
echo "ok   [uninstall] binary and config removed"
echo "smoke test passed ($step checks)"
