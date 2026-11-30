#!/usr/bin/env fish
# HBoard field-run demo: temp project, daemon, two role tokens, one task.
# Never prints a token after its first display and never writes one to a file.

set -l repo_root (git rev-parse --show-toplevel)
set -l work (mktemp -d /tmp/hboard-demo-XXXXXX)
echo "Demo project: $work"

cd $work
hboard init
echo ">> hboard validate:"
hboard validate

# Start the daemon in the background.
set -l daemon_log $work/daemon.log
hboard daemon >$daemon_log 2>&1 &
set -l daemon_pid $last_pid
sleep 1
if not kill -0 $daemon_pid 2>/dev/null
    echo "daemon failed to start; log:"; cat $daemon_log; exit 1
end
echo "Daemon running (pid $daemon_pid), UI at http://127.0.0.1:7878/login"

# Tokens are shown exactly once; keep them in variables only.
set -l builder_token (hboard token create --role builder --machine laptop-a | string replace -r '^.*token: ' '')
set -l reviewer_token (hboard token create --role reviewer --machine laptop-b | string replace -r '^.*token: ' '')
echo "Builder token (shown once): $builder_token"
echo "Reviewer token (shown once): $reviewer_token"

# Generated harness files (guardrails, not security boundaries).
hboard grants builder --harness claude-code --out $work/builder.settings.json
hboard grants reviewer --harness codex --out $work/reviewer.toml
hboard mcp-config --harness claude-code > $work/.mcp.json
hboard mcp-config --harness codex > $work/codex-mcp.toml
echo "Wrote $work/builder.settings.json, $work/reviewer.toml, $work/.mcp.json, $work/codex-mcp.toml"

# File one example task through the API with the builder token.
curl -s -X POST http://127.0.0.1:7878/v1/call/file \
    -H "Authorization: Bearer $builder_token" \
    -H 'Content-Type: application/json' \
    -d '{"session_id":"demo-builder","title":"Demo: ping endpoint","criterion":"[test] GET /ping returns 200","workflow":"coding-task","team":"implementation"}'
echo

echo ""
echo "Launch a builder session (Claude Code) on computer A:"
echo "  cd $work && HBOARD_TOKEN=<builder token> claude --settings $work/builder.settings.json"
echo "Launch a reviewer session (Codex CLI) on computer B (tailnet):"
echo "  cd $work && HBOARD_TOKEN=<reviewer token> codex --config $work/reviewer.toml"
echo "Approve spec changes in the web UI: http://127.0.0.1:7878/login"
echo "Stop the daemon with: kill $daemon_pid"
