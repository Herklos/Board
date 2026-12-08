#!/usr/bin/env bash
# Bash twin of scripts/demo.fish.
# The token is printed once by hboard enroll. This script does not print it again.
set -euo pipefail
unset HBOARD_URL HBOARD_TOKEN

work="$(mktemp -d /tmp/hboard-demo-XXXXXX)"
export HOME="$work/home"
mkdir -p "$HOME"
echo "Demo project: $work (isolated HOME: $HOME)"

cd "$work"
hboard init --domain code --param check="cargo test"
touch "$HOME/.hboard/demo-home"
echo ">> hboard validate:"
hboard validate

# One project rooted at this directory. Port 0 lets the daemon pick a free port.
cat > "$HOME/.hboard/daemon.yaml" <<YAML
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $work
    trunk: main
    adapter: sqlite
    db_path: $HOME/.hboard/default/board.db
YAML
echo ">> daemon.yaml:"
cat "$HOME/.hboard/daemon.yaml"

hboard up

# One command per role. Enroll prints the token once and the launch line.
hboard enroll builder --machine laptop-a --harness claude-code --shell bash
hboard enroll reviewer --machine laptop-b --harness codex --shell bash

spec_out="$(hboard file --kind spec_row --title 'Demo: rate limit' --criterion '[test] 429 after 100 req/s' --workflow spec-change)"
printf '%s\n' "$spec_out"
spec_id="$(printf '%s\n' "$spec_out" | awk '/^record: /{print $2}')"
echo "Approve $spec_id in the web UI (the open: URL above) before the task can be claimed."
hboard file --kind task --title 'Demo: ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task --cited "$spec_id"
echo "Filed the spec row and a task that cites it. The same form is on the board page as 'New item'."

echo ""
echo "Builder on Claude Code:  (cd $work && hboard launch builder --harness claude-code)"
echo "Reviewer on Codex:       (cd $work && hboard launch reviewer --harness codex)"
echo "Reverse pairing: enroll builder --harness codex and reviewer --harness claude-code, then hboard launch."
printf 'Stop the demo daemon with: env -u HBOARD_URL -u HBOARD_TOKEN HOME=%q hboard stop\n' "$HOME"
printf 'Or run: hboard demo stop --home %q\n' "$HOME"
