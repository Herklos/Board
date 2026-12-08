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
trap 'rm -rf "$logs"' EXIT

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

check_seed --check proxy
check_seed --check-direct direct
