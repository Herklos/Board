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

# Run from the loaded .hboard/: one explicit project rooted at this directory,
# so the daemon loads "$work/.hboard/" (roles, teams, workflows, skills).
cat > "$HOME/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:7878
projects:
  - name: default
    repo_path: $work
    trunk: main
    adapter: sqlite
    db_path: $HOME/.hboard/default/board.db
YAML
echo ">> daemon.yaml (the daemon runs from the loaded .hboard/):"
cat "$HOME/.hboard/daemon.yaml"

hboard daemon >"$work/daemon.log" 2>&1 &
daemon_pid=$!
sleep 1
if ! kill -0 "$daemon_pid" 2>/dev/null; then
    echo "daemon failed to start; log:"; cat "$work/daemon.log"; exit 1
fi
echo "Daemon running (pid $daemon_pid), UI at http://127.0.0.1:7878/login"

builder_token="$(hboard token create --role builder --machine laptop-a | sed 's/^.*token: //' | head -n 1)"
reviewer_token="$(hboard token create --role reviewer --machine laptop-b | sed 's/^.*token: //' | head -n 1)"
echo "Builder token (shown once): $builder_token"
echo "Reviewer token (shown once): $reviewer_token"

hboard grants builder --harness claude-code --out "$work/builder.settings.json"
hboard grants reviewer --harness codex --out "$work/reviewer.toml"
hboard mcp-config --harness claude-code > "$work/.mcp.json"
hboard mcp-config --harness codex > "$work/codex-mcp.toml"
echo "Wrote settings files into $work"

# File two example items with the CLI (uses the UI secret from "$HOME/.hboard/ui-secret"):
# one task on coding-task, and one spec row on spec-change - the spec-change
# flow ends in `gate: human.approve`, which produces the gate decision below.
hboard file --kind task --title 'Demo: ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task
hboard file --kind spec_row --title 'Demo: rate limit' --criterion '[test] 429 after 100 req/s' --workflow spec-change
echo "Filed both items. Once the planner and reviewer steps of the spec row have run,"
echo "its gate approval appears on the needs-you list (http://127.0.0.1:7878/ after"
echo "logging in) - that is where the gate decision happens: press Approve or Decline."
echo "The same form is on the board page as 'New item'."

echo ""
echo "Builder (Claude Code, computer A):  cd $work && HBOARD_TOKEN=<builder token> claude --settings $work/builder.settings.json"
echo "Reviewer (Codex CLI, computer B):   cd $work && HBOARD_TOKEN=<reviewer token> codex --config $work/reviewer.toml"
echo "Web UI approvals: http://127.0.0.1:7878/login   (stop daemon: kill $daemon_pid)"
