# PL-87 OpenCode serve spike

OpenCode npm `opencode-ai@1.19.6`, HBoard built from `a6e5d74`,
macOS 27.2.1 (26B131), Apple M4 arm64, 24 GiB RAM, normal user.
Neither `ANTHROPIC_API_KEY` nor `OPENAI_API_KEY` was set. The fixture
is a loopback OpenAI-compatible SSE endpoint with scripted tool calls.
It exercises OpenCode and the actual HBoard daemon and MCP shim.
Its token usage is artificial.

Rerun from the repository root with Python 3 and the pinned npm package:

```sh
npm install --prefix /tmp/hboard-pl87-opencode opencode-ai@1.19.6
OC=/tmp/hboard-pl87-opencode/node_modules/.bin/opencode
"$OC" --version
cargo build -p hboard
```

The probe uses temporary homes, loopback ports and process groups. It
creates credentials in memory, passes server credentials in the
environment, and cleans up the servers and temporary files on exit.
The first request for a directory has a two-minute timeout.

## 1. Real HBoard MCP

**Yes.** OpenCode listed 11 `hboard_*` tools. The scripted turn joined
and received a step from `claim_next`. The real daemon log confirmed
both calls succeeded, and the Agents endpoint counted each once.
The model field in the HBoard join is the example board's configured
`claude-sonnet-4` label. The actual provider for this run was local.
The MCP entry used `"environment": {"HBOARD_TOKEN": "{env:HBOARD_TOKEN}"}`.

The token was absent from the process argument column, both temporary
project trees, and all regular files under the OpenCode temporary home
including redirected output, OpenCode logs and its session database.
The macOS same-user environment view of `ps` could see it. This matters
for the runner's local trust boundary.

```sh
python3 scripts/spikes/opencode/probe.py mcp --opencode "$OC"
```

```text
health {'healthy': True, 'version': '1.19.6'}
unauthenticated health HTTP 401
MCP status {'hboard': 'connected'}
prompt_async HTTP 204
claim returned a step: True
agents usage [{'by_tool': {'claim_next': 1, 'join': 1}, 'calls_24h': 2, 'calls_7d': 2, 'submits_7d': 0}]
token matches in project files: 0
token matches in OpenCode files/logs: 0
token in ps command column: False
token in ps environment view: True
```

## 2. Unattended permissions

**Untested: no key.** The fixture exercised the explicit `hboard_*`
allow rule with a default deny. Denied-call latency and reason, scoped
edit and bash rules, a pending ask, and rejection via HTTP remain untested.

```sh
if [ -z "${ANTHROPIC_API_KEY:-}" ] && [ -z "${OPENAI_API_KEY:-}" ]; then
  printf '%s\n' 'untested: no key'
fi
```

```text
untested: no key
```

## 3. Idle and re-prompt

**Untested: no key.** A real model's use of previous context and the exact
input and output tokens for a one-line re-prompt were untested. The
scripted continuation in question 4 verifies transport and persistence.

```sh
if [ -z "${ANTHROPIC_API_KEY:-}" ] && [ -z "${OPENAI_API_KEY:-}" ]; then
  printf '%s\n' 'untested: no key'
fi
```

```text
untested: no key
```
