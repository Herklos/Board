#!/usr/bin/env fish
# Probe the hboard mcp shim with four lines and print PASS/FAIL per expectation.
# Usage: scripts/probe-shim.fish [path-to-hboard-binary]

set -l bin $argv[1]
if test -z "$bin"
    set bin hboard
end

set -l out (mktemp /tmp/hboard-probe-XXXXXX)
set -l lines \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-06-18"}}}' \
    '{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-11-25"}}}'

for l in $lines
    echo $l
end | HBOARD_TOKEN=probe-token HBOARD_PROJECT=probe-project $bin mcp >$out 2>/dev/null

set -l responses (cat $out | string match -r '"id"')
echo "--- shim responses ---"
cat $out
echo "--- checks ---"

# 1. legacy initialize answered with a result carrying protocolVersion
if grep -q '"id":1' $out; and grep -q 'protocolVersion' $out
    echo "PASS legacy initialize answered with protocolVersion"
else
    echo "FAIL legacy initialize answered with protocolVersion"
end
# 2. the notification got no reply (only 3 responses for 4 lines)
set -l count (count $responses)
if test $count -eq 3
    echo "PASS notification got no reply"
else
    echo "FAIL notification got no reply (got $count responses)"
end
# 3. server/discover answered (id 2)
if grep -q '"id":2' $out
    echo "PASS server/discover answered"
else
    echo "FAIL server/discover answered"
end
# 4. tools/list answered with a tools array (id 3)
if grep -q '"id":3' $out; and grep -q '"tools"' $out
    echo "PASS tools/list answered with tools"
else
    echo "FAIL tools/list answered with tools"
end
rm -f $out
