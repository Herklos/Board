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
    local name="$1" status=0
    shift
    if "$verbose"; then
        set +e
        "$@" 2>&1 | tee "$work/$name.log"
        status=${PIPESTATUS[0]}
        set -e
    else
        "$@" >"$work/$name.log" 2>&1 || status=$?
    fi
    if [[ "$status" -ne 0 ]]; then
        printf 'UI VERIFY FAILED (%s)\n' "$name" >&2
        if ! "$verbose"; then cat "$work/$name.log" >&2; fi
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

repo="$(dirname "$app_dir")"
if [[ -z "${HBOARD_BIN:-}" ]]; then
    HBOARD_BIN="$repo/target/debug/hboard"
fi
export HBOARD_BIN
if [[ ! -x "$HBOARD_BIN" ]]; then
    printf 'UI VERIFY FAILED (check-layout): HBOARD_BIN is not an executable (%s)\n' "$HBOARD_BIN" >&2
    exit 1
fi
if [[ ! -x "$CHROME" ]]; then
    printf 'UI VERIFY FAILED (check-layout): browser missing (%s)\n' "$CHROME" >&2
    exit 1
fi

layout_worlds=(
    org-sharing empty solo-day overnight crowded hostile multilingual many-projects
    degraded hostile-all degraded-all unreadable
)
for world in "${layout_worlds[@]}"; do
    run "layout-$world" timeout 900 "$bun_bin" "$app_dir/scripts/check-layout.ts" "$world"
    run "settings-$world" timeout 300 "$bun_bin" "$app_dir/scripts/check-settings.ts" "$world"
done
run domains timeout 300 "$bun_bin" "$app_dir/scripts/check-domains.ts"
run domain-templates timeout 300 "$bun_bin" "$app_dir/scripts/check-domain-templates.ts"
run links-tags timeout 300 "$bun_bin" "$app_dir/scripts/check-links-tags.ts"
run real-daemon bash "$app_dir/scripts/check-real-daemon.sh"

contract="$(awk '/^[0-9]+ passed, 0 failed$/ { print $1 }' "$work/exact.log")"
test -n "$contract"
unit="$(awk '/^[[:space:]]*[0-9]+ pass$/ { print $1 }' "$work/bun.log")"
test -n "$unit"
printf 'UI VERIFY OK %s tests\n' "$((contract + unit + 22))"
printf 'UI VERIFY stages: check-layout %s worlds, check-settings %s worlds, check-domains, check-domain-templates, check-real-daemon\n' \
    "${#layout_worlds[@]}" "${#layout_worlds[@]}"
not_run=()
while IFS= read -r line; do
    [[ -n "$line" ]] && not_run+=("$line")
done < <(grep -h '^NOT RUN:' "$work"/*.log 2>/dev/null || true)
printf 'Not run:\n'
if [[ ${#not_run[@]} -gt 0 ]]; then
    printf '  %s\n' "${not_run[@]}"
else
    printf '  None\n'
fi
