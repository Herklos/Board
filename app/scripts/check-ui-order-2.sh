#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
export CARGO_NET_OFFLINE=true
unset HBOARD_APP_DIR

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
ran=()
skipped=()

check_seed() {
    local mode="$1" label="$2" log="$logs/$2.log"
    echo "Real daemon checks ($label)"
    timeout 240 bash app/scripts/seed-demo.sh "$mode" | tee "$log"
    ran+=("Real daemon UI ($label)")
    grep -Fxq 'Loopback hboard pair issued a public_url link on the wildcard daemon.' "$log"
    ran+=("Wildcard loopback pairing ($label)")
    if grep -Fxq 'NOT RUN: no tailnet address' "$log"; then
        skipped+=("Non-loopback login ($label): no tailnet address")
    elif grep -Fxq 'The real wildcard daemon returned pair_required from this machine’s tailnet address.' "$log"; then
        ran+=("Non-loopback login ($label)")
    else
        echo "Missing non-loopback login outcome ($label)" >&2
        return 1
    fi
}

echo 'UI verification'
timeout 1800 bash app/scripts/ui-verify.sh
ran+=('UI verification')
test -s app/dist/index.html
timeout 900 cargo build --locked -p hboard
export HBOARD_BIN="$PWD/target/debug/hboard"
check_seed --check proxy
check_seed --check-direct direct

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
