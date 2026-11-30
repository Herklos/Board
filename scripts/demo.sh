#!/usr/bin/env bash
# Bash twin of scripts/demo.fish.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
work="$(mktemp -d /tmp/hboard-demo-XXXXXX)"
export HOME="$work/home"
mkdir -p "$HOME"
echo "Demo project: $work (isolated HOME: $HOME)"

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

echo "File one example task in the web UI after logging in:"
echo "  title 'Demo: ping endpoint', criterion '[test] GET /ping returns 200',"
echo "  workflow coding-task, team implementation"

echo ""
echo "Builder (Claude Code, computer A):  cd $work && HBOARD_TOKEN=<builder token> claude --settings $work/builder.settings.json"
echo "Reviewer (Codex CLI, computer B):   cd $work && HBOARD_TOKEN=<reviewer token> codex --config $work/reviewer.toml"
echo "Web UI approvals: http://127.0.0.1:7878/login   (stop daemon: kill $daemon_pid)"
