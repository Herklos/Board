#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
repo="$(dirname "$app_dir")"
binary="${HBOARD_BIN:-$repo/target/debug/hboard}"
if [[ ! -x "$binary" ]]; then
    echo 'Build hboard first or set HBOARD_BIN to a built hboard executable.' >&2
    exit 1
fi

demo="$(mktemp -d "${TMPDIR:-/tmp}/hboard-ui-demo.XXXXXX")"
daemon_pid=''
proxy_pid=''
cleanup() {
    if [[ -n "$proxy_pid" ]]; then kill "$proxy_pid" 2>/dev/null || true; wait "$proxy_pid" 2>/dev/null || true; fi
    if [[ -n "$daemon_pid" ]]; then kill "$daemon_pid" 2>/dev/null || true; wait "$daemon_pid" 2>/dev/null || true; fi
    rm -rf "$demo"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p "$demo/home/.hboard" "$demo/project"
cp -R "$repo/examples/hboard" "$demo/project/.hboard"
cat > "$demo/home/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $demo/project
    trunk: main
    adapter: sqlite
    db_path: $demo/project/board.db
YAML
env HOME="$demo/home" "$binary" daemon > "$demo/daemon.log" 2>&1 &
daemon_pid=$!

wait_for_line() {
    local pid="$1" log="$2" pattern="$3" attempt line
    for ((attempt=0; attempt<100; attempt++)); do
        if line="$(grep -m1 "$pattern" "$log")"; then printf '%s\n' "$line"; return; fi
        if ! kill -0 "$pid" 2>/dev/null; then break; fi
        sleep 0.1
    done
    echo 'A demo server failed to announce its address.' >&2
    return 1
}
address="$(wait_for_line "$daemon_pid" "$demo/daemon.log" '^listening on 127\.0\.0\.1:')"
address="${address#listening on }"
env HOME="$demo/home" "$bun_bin" "$app_dir/scripts/dev-proxy.ts" --daemon "$address" > "$demo/proxy.log" 2>&1 &
proxy_pid=$!
origin="$(wait_for_line "$proxy_pid" "$demo/proxy.log" '^http://127\.0\.0\.1:')"

if [[ "${1:-}" == '--check' ]]; then
    timeout 120 "$bun_bin" "$app_dir/scripts/check-web.ts" "$app_dir/dist" "$origin" "$demo/home/.hboard/ui-secret"
else
    printf 'Open %sapp/\nDemo secret file: %s\n' "$origin" "$demo/home/.hboard/ui-secret"
    wait "$proxy_pid"
fi
