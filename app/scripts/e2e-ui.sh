#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
free_kb="$(df -Pk "$app_dir" | awk 'END { print $4 }')"
if (( free_kb < 3 * 1024 * 1024 )); then
    echo 'NOT RUN: less than 3 GB free disk space' >&2
    exit 1
fi

case "${1:-}" in
    world) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/world.ts" "$@" ;;
    layout) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-layout.ts" "$@" ;;
    *) echo 'Usage: e2e-ui.sh {world <name>|layout <name> [width] [screen]}' >&2; exit 2 ;;
esac
