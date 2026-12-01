#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
test "$(git -C "$exact_dir" rev-parse HEAD)" = "$(cat "$app_dir/exact.pin")"
mkdir -p "$app_dir/.work"
cd "$app_dir/ui"
timeout 1800 "$bun_bin" exact.mjs web-build --render none --out "$app_dir/.work/raw-web"
"$bun_bin" "$app_dir/scripts/package-web.ts" "$app_dir/.work/raw-web" "$app_dir/dist"
