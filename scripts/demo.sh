#!/usr/bin/env bash
# Bash twin of scripts/demo.fish.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
work="$(mktemp -d /tmp/hboard-demo-XXXXXX)"
echo "Demo project: $work"

cd "$work"
hboard init
echo ">> hboard validate:"
hboard validate

hboard daemon >"$work/daemon.log" 2>&1 &
daemon_pid=$!
sleep 1
if ! kill -0 "$daemon_pid" 2>/dev/null; then
    echo "daemon failed to start; log:"; cat "$work/daemon.log"; exit 1
fi
echo "Daemon running (pid $daemon_pid), UI at http://127.0.0.1:7878/login"

builder_token="$(hboard token create --role builder --machine laptop-a | sed 's/^.*token: //')"
reviewer_token="$(hboard token create --role reviewer --machine laptop-b | sed 's/^.*token: //')"
echo "Builder token (shown once): $builder_token"
echo "Reviewer token (shown once): $reviewer_token"

hboard grants builder --harness claude-code --out "$work/builder.settings.json"
hboard grants reviewer --harness codex --out "$work/reviewer.toml"
hboard mcp-config --harness claude-code > "$work/.mcp.json"
hboard mcp-config --harness codex > "$work/codex-mcp.toml"
echo "Wrote settings files into $work"

curl -s -X POST http://127.0.0.1:7878/v1/call/file \
    -H "Authorization: Bearer $builder_token" \
    -H 'Content-Type: application/json' \
    -d '{"session_id":"demo-builder","title":"Demo: ping endpoint","criterion":"[test] GET /ping returns 200","workflow":"coding-task","team":"implementation"}'
echo

echo ""
echo "Builder (Claude Code, computer A):  cd $work && HBOARD_TOKEN=<builder token> claude --settings $work/builder.settings.json"
echo "Reviewer (Codex CLI, computer B):   cd $work && HBOARD_TOKEN=<reviewer token> codex --config $work/reviewer.toml"
echo "Web UI approvals: http://127.0.0.1:7878/login   (stop daemon: kill $daemon_pid)"
