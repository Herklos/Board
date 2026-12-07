#!/usr/bin/env bash
# Q0: the night gate. Stops at the first failure; prints exactly one line
# "VERIFY OK <n> tests" only when everything passed.
# Usage: bash scripts/verify.sh   (from anywhere; cds to the repo root)
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="${CARGO_TARGET_DIR:-$PWD/target}/debug/hboard"
LOG="$(mktemp /tmp/hboard-verify-XXXXXX)"
DAEMON_PID=""
cleanup() {
    if [ -n "$DAEMON_PID" ] && kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill "$DAEMON_PID" 2>/dev/null || true
        wait "$DAEMON_PID" 2>/dev/null || true
    fi
    rm -f "$LOG"
}
trap cleanup EXIT

fail() { echo "VERIFY FAIL: $*" >&2; exit 1; }
step() { echo "== $*"; }

check_s2_binary_copies() {
    local path temp_root="${TMPDIR:-/tmp}"
    for path in /tmp/hboard-s2-bin-* "${temp_root%/}"/hboard-s2-bin-*; do
        if [ -e "$path" ] || [ -L "$path" ]; then
            fail "leftover s2_up binary copy directory: $path"
        fi
    done
}

check_s2_binary_copies

step "build + cargo test --workspace"
timeout 900 cargo test --workspace >"$LOG" 2>&1 || { tail -30 "$LOG"; fail "cargo test --workspace"; }
passed=$(grep -E '^test result' "$LOG" | awk '{s+=$4} END {print s+0}')
failed=$(grep -E '^test result' "$LOG" | awk '{s+=$6} END {print s+0}')
[ "$failed" -eq 0 ] || fail "$failed tests failed (see $LOG)"
echo "   tests: $passed passed, $failed failed"

step "H1 failpoint pass: cargo test -p hboard --features failpoints"
# The crash tests only compile with the failpoints feature; the spawned
# daemon binary is rebuilt with it for this pass (HBOARD_FAILPOINT is unset
# everywhere else, so no other test can abort).
timeout 900 cargo test -p hboard --features failpoints >"$LOG" 2>&1 || { tail -30 "$LOG"; fail "failpoint tests"; }
fp_passed=$(grep -E '^test result' "$LOG" | awk '{s+=$4} END {print s+0}')
fp_failed=$(grep -E '^test result' "$LOG" | awk '{s+=$6} END {print s+0}')
[ "$fp_failed" -eq 0 ] || fail "$fp_failed failpoint tests failed"
echo "   failpoint pass: $fp_passed passed, $fp_failed failed"

step "cargo fmt --check"
cargo fmt --check || fail "cargo fmt --check"

step "cargo clippy --workspace --all-targets -- -D warnings"
timeout 900 cargo clippy --workspace --all-targets -- -D warnings >"$LOG" 2>&1 || { tail -30 "$LOG"; fail "clippy"; }

step "cargo clippy -p hboard --all-targets --features failpoints -- -D warnings"
timeout 900 cargo clippy -p hboard --all-targets --features failpoints -- -D warnings >"$LOG" 2>&1 || { tail -30 "$LOG"; fail "clippy failpoints"; }

step "dependency rules"
# rusqlite may only be a DIRECT dependency of hboard-sqlite (depth 1).
for c in hboard-core hboard-mcp hboard hboard-sqlite; do
    if cargo tree -p "$c" -e normal --depth 1 2>/dev/null | grep -q rusqlite; then
        [ "$c" = hboard-sqlite ] || fail "rusqlite is a direct dependency of $c"
    fi
done
cargo tree -p hboard-sqlite -e normal --depth 1 2>/dev/null | grep -q rusqlite || fail "hboard-sqlite must use rusqlite"
cargo tree -p hboard-core -e normal 2>/dev/null | grep -qE 'rusqlite|axum|tokio|reqwest' && fail "hboard-core must not depend on tokio/axum/reqwest/rusqlite" || true
cargo tree -p hboard-mcp -e normal 2>/dev/null | grep -qE 'axum|rusqlite' && fail "hboard-mcp must not depend on axum/rusqlite" || true

step "daemon --check on the shipped example configuration"
W="$(mktemp -d /tmp/hboard-verify-home-XXXXXX)"
export HOME="$W"
mkdir -p "$HOME/.hboard"
mkdir -p "$W/proj"
cp -r examples/hboard "$W/proj/.hboard"
cat > "$HOME/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $W/proj
    trunk: main
    adapter: sqlite
    db_path: $W/proj/board.db
YAML
out="$("$BIN" daemon --check 2>&1)" || fail "daemon --check exited non-zero: $out"
first="$(printf '%s\n' "$out" | head -n 1)"
last="$(printf '%s\n' "$out" | tail -n 1)"
printf '%s\n' "$first" | grep -q '^project ' || fail "daemon --check did not name the project: $out"
[ "$last" = "ok" ] || fail "daemon --check printed: $out"
rm -rf "$W"
unset HOME

step "probe-shim.sh against a throwaway daemon (temp HOME, port 0)"
W="$(mktemp -d /tmp/hboard-verify-daemon-XXXXXX)"
export HOME="$W"
mkdir -p "$HOME/.hboard"
mkdir -p "$W/proj"
cp -r examples/hboard "$W/proj/.hboard"
cat > "$HOME/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $W/proj
    trunk: main
    adapter: sqlite
    db_path: $W/proj/board.db
YAML
"$BIN" daemon >"$W/daemon.log" 2>"$W/daemon.err" &
DAEMON_PID=$!
for i in $(seq 1 50); do
    line="$(head -n1 "$W/daemon.log" 2>/dev/null || true)"
    case "$line" in listening\ on\ *) break;; esac
    kill -0 "$DAEMON_PID" 2>/dev/null || { cat "$W/daemon.log"; fail "daemon died at start"; }
    sleep 0.1
done
case "$line" in listening\ on\ *) ;; *) fail "no listening line: $line";; esac
addr="${line#listening on }"
export HBOARD_URL="http://$addr"
probe_out="$(timeout 120 bash scripts/probe-shim.sh "$BIN" 2>&1)" || { echo "$probe_out"; fail "probe-shim.sh"; }
echo "$probe_out" | grep -q FAIL && { echo "$probe_out"; fail "probe-shim reported FAIL"; } || true
kill "$DAEMON_PID" 2>/dev/null || true
wait "$DAEMON_PID" 2>/dev/null || true
DAEMON_PID=""
rm -rf "$W"
unset HOME HBOARD_URL

step "no leftover hboard daemon from this run"
leftover="$(pgrep -f "$BIN daemon" || true)"
[ -z "$leftover" ] || fail "leftover hboard daemon pids: $leftover"

step "no leftover s2_up binary copies"
check_s2_binary_copies

echo "VERIFY OK $((passed + fp_passed)) tests (default $passed + failpoint $fp_passed)"
