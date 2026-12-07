#!/usr/bin/env bash
set -euo pipefail

verbose=false
case "$#:${1:-}" in
    0:) ;;
    1:-v) verbose=true ;;
    *) printf 'Usage: %s [-v]\n' "${0##*/}" >&2; exit 2 ;;
esac

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
mkdir -p "$app_dir/.work"
work="$(mktemp -d "$app_dir/.work/verify.XXXXXX")"
trap 'rm -rf "$work"' EXIT
run() {
    local name="$1" status
    shift
    if "$verbose"; then
        "$@" 2>&1 | tee "$work/$name.log"
    elif "$@" >"$work/$name.log" 2>&1; then
        return 0
    else
        status=$?
        printf 'UI VERIFY FAILED (%s)\n' "$name" >&2
        cat "$work/$name.log" >&2
        return "$status"
    fi
}
exact_tests() {
    (cd "$app_dir/ui" && timeout 900 "$bun_bin" exact.mjs test web)
}
run build bash "$app_dir/scripts/build.sh"
run exact exact_tests
run bun env -u FORCE_COLOR NO_COLOR=1 timeout 900 "$bun_bin" test "$app_dir/scripts"
run source "$bun_bin" "$app_dir/scripts/check-source.ts" "$app_dir/ui"
run bundle "$bun_bin" "$app_dir/scripts/check-bundle.ts" "$app_dir/dist"
run web timeout 120 "$bun_bin" "$app_dir/scripts/check-web.ts" "$app_dir/dist"
run inbox-all timeout 120 "$bun_bin" "$app_dir/scripts/check-inbox-all.ts" "$app_dir/dist"
contract="$(awk '/^[0-9]+ passed, 0 failed$/ { print $1 }' "$work/exact.log")"
test -n "$contract"
unit="$(awk '/^[[:space:]]*[0-9]+ pass$/ { print $1 }' "$work/bun.log")"
test -n "$unit"
printf 'UI VERIFY OK %s tests\n' "$((contract + unit + 21))"
