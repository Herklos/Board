#!/usr/bin/env bash
# Real daemon UI checks extracted from check-ui-order-2.sh so ui-verify can run
# them without calling the Rust gate (scripts/verify.sh).
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source app/scripts/exact-env.sh

if [[ -z "${HBOARD_BIN:-}" || ! -x "$HBOARD_BIN" ]]; then
    printf 'UI VERIFY FAILED (check-real-daemon): HBOARD_BIN is not an executable (%s)\n' "${HBOARD_BIN:-unset}" >&2
    exit 1
fi
export HBOARD_BIN

logs="$(mktemp -d)"
port_save_pid=""
port_save_home=""
cleanup_port_save() {
    if [[ -n "${port_save_pid}" ]]; then
        local pid="$port_save_pid"
        port_save_pid=""
        kill "$pid" 2>/dev/null || true
        local _
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            if ! kill -0 "$pid" 2>/dev/null; then
                break
            fi
            sleep 0.2
        done
        if kill -0 "$pid" 2>/dev/null; then
            kill -KILL "$pid" 2>/dev/null || true
        fi
        wait "$pid" 2>/dev/null || true
    fi
    if [[ -n "${port_save_home}" ]]; then
        rm -rf "$port_save_home"
        port_save_home=""
    fi
}
trap 'cleanup_port_save; rm -rf "$logs"' EXIT

check_seed() {
    local mode="$1" label="$2" log="$logs/$2.log"
    echo "Real daemon checks ($label)"
    timeout 240 bash app/scripts/seed-demo.sh "$mode" | tee "$log"
    grep -Fxq 'Loopback hboard pair issued a public_url link on the wildcard daemon.' "$log"
    if grep -Fxq 'NOT RUN: no tailnet address' "$log"; then
        echo "NOT RUN: no tailnet address ($label)"
    elif grep -Fxq 'The real wildcard daemon returned pair_required from this machine’s tailnet address.' "$log"; then
        echo "Non-loopback login ($label)"
    else
        echo "Missing non-loopback login outcome ($label)" >&2
        return 1
    fi
}

# Loopback login, then PATCH /v1/settings/address. The cookie is the session
# from /login, not the file secret pasted into the header.
check_local_port_save() {
    local home log listen secret cookie port yaml status
    home="$(mktemp -d)"
    port_save_home=$home
    log="$logs/port-save.log"
    mkdir -p "$home/project/.hboard" "$home/.hboard"
    cp -R examples/hboard/. "$home/project/.hboard/"
    yaml="$home/.hboard/daemon.yaml"
    cat >"$yaml" <<EOF
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $home/project
    trunk: main
    adapter: sqlite
    db_path: $home/.hboard/board.db
EOF
    HOME="$home" HBOARD_URL="http://127.0.0.1:9" \
        "$HBOARD_BIN" daemon >"$log" 2>/dev/null &
    local pid=$!
    local rc=0
    port_save_pid=$pid
    trap 'cleanup_port_save; rm -rf "$logs"' EXIT
    finish() { cleanup_port_save; return "$rc"; }
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        if grep -q '^listening on ' "$log" 2>/dev/null; then
            break
        fi
        sleep 0.2
    done
    listen="$(awk '/^listening on / { sub(/^listening on /, ""); print; exit }' "$log")"
    if [[ -z "$listen" || "$listen" == *:7878 ]]; then
        echo "local port save did not bind an ephemeral port" >&2
        rc=1
        finish
        return
    fi
    secret="$(tr -d '\n' <"$home/.hboard/ui-secret")"
    cookie="$(
        curl -sS --max-time 10 -D - -o /dev/null \
            -H "Origin: http://$listen" \
            -H 'Content-Type: application/json' \
            --data "{\"secret\":\"$secret\"}" \
            "http://$listen/login" | awk 'tolower($1)=="set-cookie:" { print $2; exit }'
    )"
    cookie="${cookie%%;*}"
    case "$cookie" in
        hboard_ui=) echo "local port save: login set no session" >&2; rc=1 ;;
        "hboard_ui=$secret") echo "local port save: cookie is the file secret" >&2; rc=1 ;;
        hboard_ui=*) ;;
        *) echo "local port save: login did not set a session cookie" >&2; rc=1 ;;
    esac
    if [[ "$rc" -ne 0 ]]; then
        finish
        return
    fi
    port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
    status="$(
        curl -sS --max-time 10 -o "$logs/port-save.json" -w '%{http_code}' \
            -X PATCH \
            -H "Origin: http://$listen" \
            -H "Cookie: $cookie" \
            -H 'Idempotency-Key: check-real-daemon-port' \
            -H 'Content-Type: application/json' \
            --data "{\"port\":$port}" \
            "http://$listen/v1/settings/address"
    )"
    if [[ "$status" != 200 ]]; then
        echo "local port save: PATCH returned $status" >&2
        rc=1
        finish
        return
    fi
    if ! grep -q "127.0.0.1:$port" "$yaml"; then
        echo "local port save: daemon.yaml was not updated" >&2
        rc=1
    else
        echo "Local login saved the daemon port"
    fi
    finish
}

check_seed --check proxy
check_seed --check-direct direct
check_local_port_save
