#!/usr/bin/env fish
# Q0: the night gate, fish twin of scripts/verify.sh. Stops at the first
# failure; prints exactly one line "VERIFY OK <n> tests" on success.
set -l repo (cd (dirname (status filename))/.. && pwd)
cd $repo

set -l BIN "$repo/target/debug/hboard"
set -l LOG (mktemp /tmp/hboard-verify-XXXXXX.log)
set -l DAEMON_PID ""

function cleanup
    if test -n "$DAEMON_PID"; and kill -0 $DAEMON_PID 2>/dev/null
        kill $DAEMON_PID 2>/dev/null
        wait $DAEMON_PID 2>/dev/null
    end
    rm -f $LOG
end
trap cleanup EXIT

function fail
    echo "VERIFY FAIL: $argv" >&2
    exit 1
end

echo "== build + cargo test --workspace"
timeout 900 cargo test --workspace >$LOG 2>&1
or begin; tail -30 $LOG; fail "cargo test --workspace"; end
set -l passed (grep -E '^test result' $LOG | awk '{s+=$4} END {print s+0}')
set -l failed (grep -E '^test result' $LOG | awk '{s+=$6} END {print s+0}')
test "$failed" -eq 0
or fail "$failed tests failed"
echo "   tests: $passed passed, $failed failed"

echo "== H1 failpoint pass: cargo test -p hboard --features failpoints"
set -l FPLOG (mktemp /tmp/hboard-verify-fp-XXXXXX.log)
timeout 900 cargo test -p hboard --features failpoints >$FPLOG 2>&1
or begin; tail -30 $FPLOG; fail "failpoint tests"; end
set -l fp_passed (grep -E '^test result' $FPLOG | awk '{s+=$4} END {print s+0}')
set -l fp_failed (grep -E '^test result' $FPLOG | awk '{s+=$6} END {print s+0}')
rm -f $FPLOG
test "$fp_failed" -eq 0
or fail "$fp_failed failpoint tests failed"
echo "   failpoint pass: $fp_passed passed, $fp_failed failed"

echo "== cargo fmt --check"
cargo fmt --check
or fail "cargo fmt --check"

echo "== cargo clippy --workspace --all-targets -- -D warnings"
timeout 900 cargo clippy --workspace --all-targets -- -D warnings >$LOG 2>&1
or begin; tail -30 $LOG; fail "clippy"; end

echo "== dependency rules"
# rusqlite may only be a DIRECT dependency of hboard-sqlite (depth 1).
for c in hboard-core hboard-mcp hboard hboard-sqlite
    if cargo tree -p $c -e normal --depth 1 2>/dev/null | grep -q rusqlite; and test "$c" != hboard-sqlite
        fail "rusqlite is a direct dependency of $c"
    end
end
cargo tree -p hboard-sqlite -e normal --depth 1 2>/dev/null | grep -q rusqlite
or fail "hboard-sqlite must use rusqlite"
if cargo tree -p hboard-core -e normal 2>/dev/null | grep -qE 'rusqlite|axum|tokio|reqwest'
    fail "hboard-core must not depend on tokio/axum/reqwest/rusqlite"
end
if cargo tree -p hboard-mcp -e normal 2>/dev/null | grep -qE 'axum|rusqlite'
    fail "hboard-mcp must not depend on axum/rusqlite"
end

echo "== daemon --check on the shipped example configuration"
set -l W (mktemp -d /tmp/hboard-verify-home-XXXXXX)
set -gx HOME $W
mkdir -p $HOME/.hboard
mkdir -p $W/proj
cp -r examples/hboard $W/proj/.hboard
printf 'listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: %s\n    trunk: main\n    adapter: sqlite\n    db_path: %s\n' $W/proj $W/proj/board.db > $HOME/.hboard/daemon.yaml
set -l out ("$BIN" daemon --check 2>&1)
or fail "daemon --check exited non-zero: $out"
test "$out" = "ok"
or fail "daemon --check printed: $out"
rm -rf $W
set -e HOME

echo "== probe-shim.sh against a throwaway daemon (temp HOME, port 0)"
set -l W (mktemp -d /tmp/hboard-verify-daemon-XXXXXX)
set -gx HOME $W
mkdir -p $HOME/.hboard
mkdir -p $W/proj
cp -r examples/hboard $W/proj/.hboard
printf 'listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: %s\n    trunk: main\n    adapter: sqlite\n    db_path: %s\n' $W/proj $W/proj/board.db > $HOME/.hboard/daemon.yaml
"$BIN" daemon >$W/daemon.log 2>$W/daemon.err &
set DAEMON_PID $last_pid
set -l line ""
for i in (seq 1 50)
    set line (head -n1 $W/daemon.log 2>/dev/null)
    string match -q 'listening on *' -- $line; and break
    kill -0 $DAEMON_PID 2>/dev/null; or begin; cat $W/daemon.log; fail "daemon died at start"; end
    sleep 0.1
end
string match -q 'listening on *' -- $line
or fail "no listening line: $line"
set -l addr (string replace 'listening on ' '' -- $line)
set -gx HBOARD_URL "http://$addr"
set -l probe_out (timeout 120 bash scripts/probe-shim.sh "$BIN" 2>&1)
or begin; echo $probe_out; fail "probe-shim.sh"; end
if string match -q '*FAIL*' -- $probe_out
    echo $probe_out
    fail "probe-shim reported FAIL"
end
kill $DAEMON_PID 2>/dev/null
wait $DAEMON_PID 2>/dev/null
set DAEMON_PID ""
rm -rf $W
set -e HOME HBOARD_URL

echo "== no leftover hboard daemon from this run"
set -l leftover (pgrep -f "$BIN daemon")
if test -n "$leftover"
    fail "leftover hboard daemon pids: $leftover"
end

echo "VERIFY OK (math $passed + $fp_passed) tests (default $passed + failpoint $fp_passed)"
