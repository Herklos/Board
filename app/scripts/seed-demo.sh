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

case "${1:-}" in
    --check)
        timeout 120 "$bun_bin" "$app_dir/scripts/check-real-ui.ts" "$origin" "$demo"
        ;;
    --check-direct)
        timeout 120 "$bun_bin" "$app_dir/scripts/check-real-ui.ts" "http://$address" "$demo"
        ;;
    *)
        printf 'Open %sapp/\nDirect daemon: http://%s/app/\nDemo secret file: %s\n' \
            "$origin" "$address" "$demo/home/.hboard/ui-secret"
        wait "$proxy_pid"
        ;;
esac
