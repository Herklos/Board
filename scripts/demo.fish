#!/usr/bin/env fish
# HBoard field-run demo: temp project, daemon, two role enrollments, one task.
# The token is printed once by hboard enroll. This script does not print it again.

set -l work (mktemp -d /tmp/hboard-demo-XXXXXX)
set -gx HOME $work/home
mkdir -p $HOME
echo "Demo project: $work (isolated HOME: $HOME)"

cd $work
hboard init
echo ">> hboard validate:"
hboard validate

# One project rooted at this directory. Port 0 lets the daemon pick a free port.
printf 'listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: %s\n    trunk: main\n    adapter: sqlite\n    db_path: %s/.hboard/default/board.db\n' $work $HOME > $HOME/.hboard/daemon.yaml
echo ">> daemon.yaml:"
cat $HOME/.hboard/daemon.yaml

hboard up

# One command per role. Enroll prints the token once and the launch line.
hboard enroll builder --machine laptop-a --harness claude-code --shell fish
hboard enroll reviewer --machine laptop-b --harness codex --shell fish

hboard file --kind task --title 'Demo: ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task
hboard file --kind spec_row --title 'Demo: rate limit' --criterion '[test] 429 after 100 req/s' --workflow spec-change
echo "Filed both items. Gate approvals show up on the needs-you list after you log in."
echo "The same form is on the board page as 'New item'."

echo ""
echo "Builder on Claude Code:  cd $work; and hboard launch builder --harness claude-code"
echo "Reviewer on Codex:       cd $work; and hboard launch reviewer --harness codex"
echo "Reverse pairing: enroll builder --harness codex and reviewer --harness claude-code, then hboard launch."
echo "Stop the daemon with: hboard stop"
