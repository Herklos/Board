#!/usr/bin/env bash
# Bash twin of scripts/probe-shim.fish.
set -u
bin="${1:-hboard}"
out="$(mktemp /tmp/hboard-probe-XXXXXX)"

printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-06-18"}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-11-25"}}}' \
  | HBOARD_TOKEN=probe-token HBOARD_PROJECT=probe-project "$bin" mcp >"$out" 2>/dev/null

echo "--- shim responses ---"; cat "$out"; echo "--- checks ---"
grep -q '"id":1' "$out" && grep -q 'protocolVersion' "$out" \
  && echo "PASS legacy initialize answered with protocolVersion" \
  || echo "FAIL legacy initialize answered with protocolVersion"
count=$(grep -c '"id"' "$out" || true)
[ "$count" -eq 3 ] \
  && echo "PASS notification got no reply" \
  || echo "FAIL notification got no reply (got $count responses)"
grep -q '"id":2' "$out" \
  && echo "PASS server/discover answered" \
  || echo "FAIL server/discover answered"
grep -q '"id":3' "$out" && grep -q '"tools"' "$out" \
  && echo "PASS tools/list answered with tools" \
  || echo "FAIL tools/list answered with tools"
rm -f "$out"
