#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
mkdir -p "$app_dir/.work"
work="$(mktemp -d "$app_dir/.work/transport.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir "$work/transport"
cp "$app_dir/ui/exact.mjs" "$work/transport/"
cat > "$work/transport/app.json" <<'JSON'
{"name":"Transport probe","app":{"id":"com.hboard.transport","name":"Transport probe"},"host":{"web":{"base":"/app/"}}}
JSON
cat > "$work/transport/app.contract" <<'CONTRACT'
shape ProbeResult
  text: string

routes nav
  tab home "/"
    deep "/board/:id"

component Transport
  resource result = result() as shape ProbeResult
  view
    main
      text result.text
CONTRACT
cp "$app_dir/scripts/fixtures/exact-network.ts" "$work/transport/app.ts"
(
    cd "$work/transport"
    timeout 1800 "$bun_bin" exact.mjs web-build --render none --out "$work/raw"
)
"$bun_bin" "$app_dir/scripts/package-web.ts" "$work/raw" "$work/dist"
timeout 120 "$bun_bin" "$app_dir/scripts/check-exact-network.ts" "$work/dist"
