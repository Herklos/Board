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
names=$(grep '"id":3' "$out" | grep -o '"name":"[^"]*"' | wc -l | tr -d ' ')
if [ "$names" -eq 12 ] \
  && grep -q '"name":"propose_document"' "$out" \
  && grep -q '"name":"report_papercut"' "$out" \
  && ! grep -q '"name":"ask"' "$out" \
  && ! grep -q '"name":"answer_question"' "$out" \
  && ! grep -q '"name":"pass_up"' "$out" \
  && ! grep -q '"name":"peek_work"' "$out" \
  && ! grep -q '"name":"wait_for_work"' "$out" \
  && ! grep -q '"name":"landing_acquire"' "$out"
then
  echo "PASS default tools/list has 12 names and hides question tools"
else
  echo "FAIL default tools/list has 12 names and hides question tools (got $names)"
fi
rm -f "$out"

out="$(mktemp /tmp/hboard-probe-XXXXXX)"
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-06-18"}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-11-25"}}}' \
  | HBOARD_TOKEN=probe-token HBOARD_PROJECT=probe-project HBOARD_EXPERIMENTAL=1 "$bin" mcp >"$out" 2>/dev/null
names=$(grep '"id":3' "$out" | grep -o '"name":"[^"]*"' | wc -l | tr -d ' ')
if [ "$names" -eq 19 ] \
  && grep -q '"name":"ask"' "$out" \
  && grep -q '"name":"answer_question"' "$out" \
  && grep -q '"name":"pass_up"' "$out" \
  && grep -q '"name":"propose_document"' "$out" \
  && grep -q '"name":"report_papercut"' "$out" \
  && grep -q '"name":"peek_work"' "$out" \
  && grep -q '"name":"wait_for_work"' "$out" \
  && grep -q '"name":"landing_acquire"' "$out" \
  && grep -q '"name":"landing_record"' "$out" \
  && grep -q '"trunk_sha"' "$out" \
  && grep -q '"tree_sha"' "$out"
then
  echo "PASS experimental tools/list has 19 names including question tools"
else
  echo "FAIL experimental tools/list has 19 names including question tools (got $names)"
fi
rm -f "$out"
