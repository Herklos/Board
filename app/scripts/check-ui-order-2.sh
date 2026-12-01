#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
export CARGO_NET_OFFLINE=true
unset HBOARD_APP_DIR

echo 'V2 and UI regression checks'
timeout 1800 bash app/scripts/ui-verify.sh
test -s app/dist/index.html
timeout 900 cargo build --locked -p hboard
export HBOARD_BIN="$PWD/target/debug/hboard"

echo 'V1, V3 and V4 against the real daemon through the proxy'
timeout 240 bash app/scripts/seed-demo.sh --check
echo 'V1, V3 and V4 against the real daemon directly'
timeout 240 bash app/scripts/seed-demo.sh --check-direct

echo 'V6 Rust gate with app/dist present'
test -s app/dist/index.html
timeout 1800 bash scripts/verify.sh

echo 'V5 fish syntax and CLI options'
phone_commands="$(awk '/^[[:space:]]*```fish/ { code=1; next } /^[[:space:]]*```/ { code=0; next } code' app/docs/UI_PHONE_CHECK.md)"
test -n "$phone_commands"
printf '%s\n' "$phone_commands" | fish --no-execute
"$HBOARD_BIN" daemon --help | grep -q -- '--check'
"$HBOARD_BIN" pair --help | grep -q -- '--qr'
"$HBOARD_BIN" devices list --help | grep -q -- '--url'
"$HBOARD_BIN" devices revoke --help | grep -q -- '<TARGET>'
echo 'UI ORDER 2 CLAIMS OK'
