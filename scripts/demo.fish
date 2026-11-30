#!/usr/bin/env fish
# HBoard field-run demo: temp project, daemon, two role tokens, one task.
# Never prints a token after its first display and never writes one to a file.

set -l repo_root (git rev-parse --show-toplevel)
set -l work (mktemp -d /tmp/hboard-demo-XXXXXX)
set -gx HOME $work/home
mkdir -p $HOME
echo "Demo project: $work (isolated HOME: $HOME)"

cd $work
hboard init
echo ">> hboard validate:"
hboard validate

# Run from the loaded .hboard/: one explicit project rooted at this directory,
# so the daemon loads $work/.hboard/ (roles, teams, workflows, skills).
printf 'listen: 127.0.0.1:7878\nprojects:\n  - name: default\n    repo_path: %s\n    trunk: main\n    adapter: sqlite\n    db_path: %s/.hboard/default/board.db\n' $work $HOME > $HOME/.hboard/daemon.yaml
echo ">> daemon.yaml (the daemon runs from the loaded .hboard/):"
cat $HOME/.hboard/daemon.yaml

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
set -l builder_token (hboard token create --role builder --machine laptop-a | string replace -r '^.*token: ' '' | head -n 1)
set -l reviewer_token (hboard token create --role reviewer --machine laptop-b | string replace -r '^.*token: ' '' | head -n 1)
echo "Builder token (shown once): $builder_token"
echo "Reviewer token (shown once): $reviewer_token"

# Generated harness files (guardrails, not security boundaries).
hboard grants builder --harness claude-code --out $work/builder.settings.json
hboard grants reviewer --harness codex --out $work/reviewer.toml
hboard mcp-config --harness claude-code > $work/.mcp.json
hboard mcp-config --harness codex > $work/codex-mcp.toml
echo "Wrote $work/builder.settings.json, $work/reviewer.toml, $work/.mcp.json, $work/codex-mcp.toml"

# File two example items (there is no API tool for filing; the web UI is the
# place): one task on coding-task, and one spec row on spec-change — the
# spec-change flow ends in `gate: human.approve`, which produces the gate
# decision below.
echo "After logging in at http://127.0.0.1:7878/login, file:"
echo "  1. a task:    title 'Demo: ping endpoint', criterion '[test] GET /ping returns 200',"
echo "     workflow coding-task, team implementation"
echo "  2. a spec row: title 'Demo: rate limit', criterion '[test] 429 after 100 req/s',"
echo "     workflow spec-change, team product"
echo "Once the planner and reviewer steps of the spec row have run, its gate"
echo "approval appears on the needs-you list (/) — that is where the gate"
echo "decision happens: press Approve (or Decline) on the approval row."

echo ""
echo "Launch a builder session (Claude Code) on computer A:"
echo "  cd $work && HBOARD_TOKEN=<builder token> claude --settings $work/builder.settings.json"
echo "Launch a reviewer session (Codex CLI) on computer B (tailnet):"
echo "  cd $work && HBOARD_TOKEN=<reviewer token> codex --config $work/reviewer.toml"
echo "Approve spec changes in the web UI: http://127.0.0.1:7878/login"
echo "Stop the daemon with: kill $daemon_pid"
