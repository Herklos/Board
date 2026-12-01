#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
repo="$(dirname "$app_dir")"
binary="${HBOARD_BIN:-$repo/target/debug/hboard}"
if [[ ! -x "$binary" ]]; then
    echo 'Build hboard first or set HBOARD_BIN to a built hboard executable.' >&2
    exit 1
fi

binary="$(cd "$(dirname "$binary")" && pwd -P)/$(basename "$binary")"
demo="$(mktemp -d "${TMPDIR:-/tmp}/hboard-ui-demo.XXXXXX")"
daemon_pid=''
proxy_pid=''
peer_pid=''
cleanup() {
    if [[ -n "$peer_pid" ]]; then kill "$peer_pid" 2>/dev/null || true; wait "$peer_pid" 2>/dev/null || true; fi
    if [[ -n "$proxy_pid" ]]; then kill "$proxy_pid" 2>/dev/null || true; wait "$proxy_pid" 2>/dev/null || true; fi
    if [[ -n "$daemon_pid" ]]; then kill "$daemon_pid" 2>/dev/null || true; wait "$daemon_pid" 2>/dev/null || true; fi
    rm -rf "$demo"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p "$demo/home/.hboard" "$demo/project"
cp -R "$repo/examples/hboard" "$demo/project/.hboard"
cat > "$demo/project/.hboard/workflows/ui-demo-review.yaml" <<'YAML'
name: ui-demo-review
applies_to: task
flow:
  - step: builder.implement
  - gate: human.approve
    then: { status: approved }
YAML
git -C "$demo/project" init -q -b main
git -C "$demo/project" -c user.name='HBoard UI fixture' -c user.email='fixture@example.invalid' \
    -c commit.gpgsign=false commit --quiet --allow-empty -m 'HBoard UI fixture'

cat > "$demo/home/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $demo/project
    trunk: main
    adapter: sqlite
    db_path: $demo/project/board.db
YAML
env HOME="$demo/home" HBOARD_APP_DIR="$app_dir/dist" "$binary" daemon > "$demo/daemon.log" 2>&1 &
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
timeout 120 "$bun_bin" "$app_dir/scripts/seed-data.ts" "$binary" "$demo" "http://$address"
env HOME="$demo/home" "$bun_bin" "$app_dir/scripts/dev-proxy.ts" --daemon "$address" > "$demo/proxy.log" 2>&1 &
proxy_pid=$!
origin="$(wait_for_line "$proxy_pid" "$demo/proxy.log" '^http://127\.0\.0\.1:')"

check_wildcard_daemon() {
    local peer_home="$demo/peer-home" public_url="http://hboard-phone.test:7878" line port peer_result
    mkdir -p "$peer_home/.hboard"
    sed -e 's/^listen: .*/listen: 0.0.0.0:0/' -e 's|project/board.db|project/peer-board.db|' \
        "$demo/home/.hboard/daemon.yaml" > "$peer_home/.hboard/daemon.yaml"
    printf 'listen_all_interfaces: true\npublic_url: %s\n' "$public_url" >> "$peer_home/.hboard/daemon.yaml"
    env HOME="$peer_home" "$binary" daemon > "$demo/peer.log" 2>&1 &
    peer_pid=$!
    line="$(wait_for_line "$peer_pid" "$demo/peer.log" '^listening on 0\.0\.0\.0:')"
    port="${line##*:}"
    env HOME="$peer_home" timeout 30 "$bun_bin" "$app_dir/scripts/check-wildcard-pair.ts" \
        "$binary" "http://127.0.0.1:$port" "$public_url"
    peer_result="$(timeout 30 "$bun_bin" "$app_dir/scripts/check-peer-login.ts" "$port" "$peer_home/.hboard/ui-secret")"
    kill "$peer_pid"
    wait "$peer_pid"
    peer_pid=''
    printf '%s\n' "$peer_result"
}

case "${1:-}" in
    --check|--check-direct)
        if [[ "$1" == --check-direct ]]; then origin="http://$address"; fi
        timeout 120 "$bun_bin" "$app_dir/scripts/check-real-ui.ts" "$origin" "$demo" "http://$address" "$binary"
        check_wildcard_daemon
        ;;
    *)
        printf 'Open %sapp/\nDirect daemon: http://%s/app/\nDemo secret file: %s\n' \
            "$origin" "$address" "$demo/home/.hboard/ui-secret"
        wait "$proxy_pid"
        ;;
esac
