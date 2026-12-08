#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
export CARGO_NET_OFFLINE=true
unset HBOARD_APP_DIR

ran=()
skipped=()

# Real-daemon proxy, direct, loopback public_url, and tailnet pair_required
# checks run inside ui-verify (app/scripts/check-real-daemon.sh). This script
# still runs the Rust gate afterwards, with app/dist already built:
#   cargo build --locked -p hboard && bash scripts/verify.sh
# The binary has to exist before ui-verify: that script runs the real-daemon
# checks and refuses to continue when HBOARD_BIN is missing.
timeout 900 cargo build --locked -p hboard
export HBOARD_BIN="$PWD/target/debug/hboard"
echo 'UI verification'
ui_log="$(mktemp)"
timeout 3600 bash app/scripts/ui-verify.sh | tee "$ui_log"
while IFS= read -r line; do
    [[ -n "$line" ]] && skipped+=("$line")
done < <(awk '/^Not run:$/{show=1; next} show && /^  /{sub(/^  /,""); if ($0 != "None") print}' "$ui_log")
rm -f "$ui_log"
ran+=('UI verification')
test -s app/dist/index.html

echo 'Rust gate with app/dist present'
test -s app/dist/index.html
timeout 1800 bash scripts/verify.sh
ran+=('Rust gate with app/dist present')

echo 'Phone guide CLI options'
"$HBOARD_BIN" daemon --help | grep -q -- '--check'
"$HBOARD_BIN" up --help >/dev/null
"$HBOARD_BIN" doctor --help >/dev/null
"$HBOARD_BIN" pair --help | grep -q -- '--qr'
"$HBOARD_BIN" devices list --help | grep -q -- '--url'
"$HBOARD_BIN" devices revoke --help | grep -q -- '<TARGET>'
ran+=('Phone guide CLI options')
if command -v fish >/dev/null; then
    phone_commands="$(awk '/^[[:space:]]*```fish/ { code=1; next } /^[[:space:]]*```/ { code=0; next } code' app/docs/UI_PHONE_CHECK.md)"
    test -n "$phone_commands"
    printf '%s\n' "$phone_commands" | fish --no-execute
    ran+=('Phone guide fish syntax')
else
    echo 'NOT RUN: fish missing'
    skipped+=('Phone guide fish syntax: fish missing')
fi

printf '\nPassed stages:\n'
printf '  %s\n' "${ran[@]}"
printf 'Not run:\n'
if [[ -n "${skipped[*]:-}" ]]; then
    printf '  %s\n' "${skipped[@]}"
else
    printf '  None\n'
fi
