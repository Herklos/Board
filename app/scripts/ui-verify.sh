#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
bash "$app_dir/scripts/build.sh"
work="$(mktemp -d "$app_dir/.work/verify.XXXXXX")"
trap 'rm -rf "$work"' EXIT
(
    cd "$app_dir/ui"
    timeout 900 "$bun_bin" exact.mjs test web
) 2>&1 | tee "$work/exact.log"
env -u FORCE_COLOR NO_COLOR=1 timeout 900 "$bun_bin" test "$app_dir/scripts" 2>&1 | tee "$work/bun.log"
"$bun_bin" "$app_dir/scripts/check-source.ts" "$app_dir/ui"
"$bun_bin" "$app_dir/scripts/check-bundle.ts" "$app_dir/dist"
timeout 120 "$bun_bin" "$app_dir/scripts/check-web.ts" "$app_dir/dist"
timeout 120 "$bun_bin" "$app_dir/scripts/check-inbox-all.ts" "$app_dir/dist"
contract="$(awk '/^[0-9]+ passed, 0 failed$/ { print $1 }' "$work/exact.log")"
test -n "$contract"
unit="$(awk '/^[[:space:]]*[0-9]+ pass$/ { print $1 }' "$work/bun.log")"
test -n "$unit"
printf 'UI VERIFY OK %s tests\n' "$((contract + unit + 21))"
