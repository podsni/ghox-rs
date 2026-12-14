#!/bin/bash
# usage: GHOX_GO_BIN=/path/to/go/ghox run.sh <rust-bin> < cases.txt ; cases on stdin: "[setup] ||| args [; post shell]" or plain args
RS="$(realpath "$1")"; GO="$(realpath "${GHOX_GO_BIN:?set GHOX_GO_BIN to the Go ghox binary}")"; HERE="$(cd "$(dirname "$0")" && pwd)"
pass=0; fail=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  setup=""; cmd="$line"
  if [[ "$line" == *"|||"* ]]; then setup="${line%%|||*}"; cmd="${line#*|||}"; fi
  for impl in go rs; do
    H=$(mktemp -d /tmp/ghoxdiff.XXXX); mkdir -p $H/repo
    bin=$GO; [ $impl = rs ] && bin=$RS
    ( cd $H/repo; export HOME=$H XDG_CONFIG_HOME= GIT_CONFIG_NOSYSTEM=1 BIN=$bin GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
      source "$HERE/fixtures.sh"
      eval "$setup" >/dev/null 2>&1
      eval "timeout 30 $bin $cmd" </dev/null >$H/out 2>$H/err; echo $? >$H/code )
    for f in out err; do sed -e "s#$H#<H>#g" -e 's/[0-9]\{4\}-[0-9][0-9]-[0-9][0-9]T[0-9:]*Z/<TS>/g' -e 's/ghox v0\.2\.[0-9]*/ghox v0.2.X/g' -e 's/SHA256:[A-Za-z0-9+\/]*/<FP>/g' -e 's/AAAA[A-Za-z0-9+\/]*/<KEY>/g' $H/$f > /tmp/gd_$impl.$f; done; cp $H/code /tmp/gd_$impl.code
    rm -rf $H
  done
  if cmp -s /tmp/gd_go.out /tmp/gd_rs.out && cmp -s /tmp/gd_go.err /tmp/gd_rs.err && cmp -s /tmp/gd_go.code /tmp/gd_rs.code; then
    pass=$((pass+1))
  else
    fail=$((fail+1)); echo "=== DIFF: $line"
    diff <(cat /tmp/gd_go.out; echo "--err"; cat /tmp/gd_go.err; echo "--code $(cat /tmp/gd_go.code)") <(cat /tmp/gd_rs.out; echo "--err"; cat /tmp/gd_rs.err; echo "--code $(cat /tmp/gd_rs.code)") | head -${DIFFLINES:-15}
  fi
done
echo "pass=$pass fail=$fail"
