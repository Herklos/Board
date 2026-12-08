# DOGFOOD

Fresh-machine walkthrough of work order 13, run on 2026-12-02.

The walkthrough used a temporary HOME under `/tmp` and left the account's `~/.hboard` unchanged. The temporary home was removed after the run. `claude` and `codex` were stand-in executables on `PATH`. They recorded their arguments and printed `launched`. Token values are redacted below. The live command printed each token once. Nothing listened on port 7878.

`hboard init --domain code --param check="cargo test"` writes a daemon config with an available loopback port, activates the code template, and prints the next commands and URL. The command does not ask for `check`; without `--param` and without a recognized manifest it exits with an error. Before the first startup, `hboard status` exits 2 and directs you to `hboard up`. The historical run below used `127.0.0.1:0` so the daemon selected the port at startup. Current `hboard init` without `--domain` writes a minimal project and does not copy the example roles.

Pairing A enrolls every role for Claude Code and prints bash. Pairing B enrolls every role for Codex, on a second machine name, and prints fish. Launch then execs the harness recorded in that role's env file. The recorded argv is what the stand-in executable received. It does not include the token.

After filing a record, `hboard file` prints an `open:` link using the same daemon URL as the filing request.

To stop the Bash demo, run `hboard demo stop --home PATH` with the isolated home printed by the script. The command refuses unmarked homes and ignores ambient daemon URL and token overrides.

An MCP `join` may omit `role`; the token supplies it. Set `team` to the workflow team (for example, `implementation` for a coding task). If `domains` is supplied, use names granted to the token, not the project name.

```
## init and validate

$ hboard init --domain code --param check="cargo test"
exit 0
stdout:
Created .hboard/
activated code
restart required: hboard restart
Created /tmp/hboard-dogfood-1nrPkW/home/.hboard/daemon.yaml

$ hboard validate
exit 0
stdout:
OK

## daemon config on an ephemeral port
daemon.yaml listen line: listen: 127.0.0.1:0

## up

$ hboard up
exit 0
stdout:
HBoard 0.1.0 is running at http://127.0.0.1:58840/
log: /tmp/hboard-dogfood-1nrPkW/home/.hboard/daemon.log
sign in: open the address; on this machine the secret in /tmp/hboard-dogfood-1nrPkW/home/.hboard/ui-secret works
pair another device (phone, tablet): hboard pair
project default: directory /tmp/hboard-dogfood-1nrPkW/proj; roles builder, planner, reviewer
stderr:
other devices: not reachable (listen 127.0.0.1:58840 is loopback; public_url unset)

## enroll --all, pairing A, bash, claude-code

$ hboard enroll --all --machine laptop-a --harness claude-code --shell bash
exit 0
stdout:
enrolled builder/laptop-a in project default
wrote ./.hboard/harness/.mcp.json
wrote ./.hboard/harness/builder.settings.json
export HBOARD_TOKEN='hb-<redacted>'
export HBOARD_URL='http://127.0.0.1:58840'
export HBOARD_PROJECT='default'
export HBOARD_HARNESS='claude-code'
claude --settings ./.hboard/harness/builder.settings.json
enrolled planner/laptop-a in project default
wrote ./.hboard/harness/planner.settings.json
kept ./.hboard/harness/.mcp.json
export HBOARD_TOKEN='hb-<redacted>'
export HBOARD_URL='http://127.0.0.1:58840'
export HBOARD_PROJECT='default'
export HBOARD_HARNESS='claude-code'
claude --settings ./.hboard/harness/planner.settings.json
enrolled reviewer/laptop-a in project default
wrote ./.hboard/harness/reviewer.settings.json
kept ./.hboard/harness/.mcp.json
export HBOARD_TOKEN='hb-<redacted>'
export HBOARD_URL='http://127.0.0.1:58840'
export HBOARD_PROJECT='default'
export HBOARD_HARNESS='claude-code'
claude --settings ./.hboard/harness/reviewer.settings.json

## launch builder on the recorded claude-code harness

$ hboard launch builder
exit 0
stdout:
launched
recorded argv: --settings ./.hboard/harness/builder.settings.json

## enroll --all, pairing B, fish, codex

$ hboard enroll --all --machine laptop-b --harness codex --shell fish
exit 0
stdout:
enrolled builder/laptop-b in project default
wrote ./.hboard/harness/builder.toml
wrote /tmp/hboard-dogfood-1nrPkW/home/.codex/hboard-builder.config.toml
set -gx HBOARD_TOKEN 'hb-<redacted>'
set -gx HBOARD_URL 'http://127.0.0.1:58840'
set -gx HBOARD_PROJECT 'default'
set -gx HBOARD_HARNESS 'codex'
codex --profile hboard-builder
enrolled planner/laptop-b in project default
wrote ./.hboard/harness/planner.toml
wrote /tmp/hboard-dogfood-1nrPkW/home/.codex/hboard-planner.config.toml
set -gx HBOARD_TOKEN 'hb-<redacted>'
set -gx HBOARD_URL 'http://127.0.0.1:58840'
set -gx HBOARD_PROJECT 'default'
set -gx HBOARD_HARNESS 'codex'
codex --profile hboard-planner
enrolled reviewer/laptop-b in project default
wrote ./.hboard/harness/reviewer.toml
wrote /tmp/hboard-dogfood-1nrPkW/home/.codex/hboard-reviewer.config.toml
set -gx HBOARD_TOKEN 'hb-<redacted>'
set -gx HBOARD_URL 'http://127.0.0.1:58840'
set -gx HBOARD_PROJECT 'default'
set -gx HBOARD_HARNESS 'codex'
codex --profile hboard-reviewer

## launch builder and reviewer on the recorded codex harness

$ hboard launch builder
exit 0
stdout:
launched
recorded argv: --profile hboard-builder

$ hboard launch reviewer
exit 0
stdout:
launched
recorded argv: --profile hboard-reviewer

## restart

$ hboard restart
exit 0
stdout:
hboard: restarted the daemon at http://127.0.0.1:58850 (pid 98262)

## launch refuses an env file that is not mode 600
builder.env mode before: 600

$ hboard launch builder --harness codex
exit 1
stderr:
/tmp/hboard-dogfood-1nrPkW/home/.hboard/env/builder.env is not mode 600; refusing to read a token from it

## stop

$ hboard stop
exit 0
stdout:
hboard: stopped daemon pid 98262

## daemon home is refused

$ hboard up
exit 2
stderr:
this directory's .hboard is the daemon home, not a project; run from a project directory, run hboard init in an empty one, or add a projects: entry with repo_path to ~/.hboard/daemon.yaml

$ hboard enroll --all --machine laptop-a --harness claude-code
exit 2
stderr:
this directory's .hboard is the daemon home, not a project; run from a project directory, run hboard init in an empty one, or add a projects: entry with repo_path to ~/.hboard/daemon.yaml

## restart refuses a listener that is not an hboard daemon
foreign listener: 127.0.0.1:58853 pid 98374

$ hboard init --domain code --param check="cargo test"
exit 0

$ hboard restart
exit 3
stderr:
hboard: http://127.0.0.1:58853 answers but is not an hboard daemon; refusing to signal
foreign listener still alive until this script stopped it
real ~/.hboard unchanged
```
