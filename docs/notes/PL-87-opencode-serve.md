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

## 4. Crash and restart

**Yes.** The probe waited for an in-flight local provider request, sent
SIGKILL with `os.killpg`, equivalent to `kill -9` on the isolated process
group, and restarted the same version with the same project and data
directory. `GET /session` returned the old ID. Posting a new prompt
against that ID reached idle and left both turns in the message history.
The original `/event` client got EOF in 18 ms. An OpenCode version upgrade
and the state of any interrupted HBoard lease were untested in this probe.

```sh
python3 scripts/spikes/opencode/probe.py crash --opencode "$OC"
```

```text
health {'healthy': True, 'version': '1.19.6'}
prompt_async HTTP 204
event stream after SIGKILL: EOF in 0.018s
restarted {'healthy': True, 'version': '1.19.6'}
old session listed True
prompt_async HTTP 204
resumed session idle, message roles ['user', 'assistant', 'user', 'assistant']
```

## 5. RSS of three role servers

**Yes.** Three simultaneous servers used separate ports, project and
state directories, and builder, reviewer and planner tokens from the
same disposable daemon. Each connected its HBoard MCP. The probe took
`ps -o rss=` samples in KiB after session creation and two seconds
idle, and again after each server finished one short fixture turn.
Figures cover the OpenCode PIDs only. MCP children, HBoard and the
fixture process are outside the sample.

```sh
python3 scripts/spikes/opencode/probe.py memory --opencode "$OC"
```

```text
prompt_async HTTP 204
prompt_async HTTP 204
prompt_async HTTP 204
builder pid=16033 port=57646 idle_kib=887712 after_run_kib=1234032
reviewer pid=16052 port=57675 idle_kib=687440 after_run_kib=942032
planner pid=16097 port=57699 idle_kib=464432 after_run_kib=924720
```

## 6. Route surfaces

**Yes for the calls exercised.** The fixture used classic
`POST /session`, `GET /session`, `POST /session/{id}/prompt_async`,
`GET /session/{id}/message` and `GET /event`, plus `GET /mcp` and
`GET /global/health`. No exercised call required `/api/...`.
Permission routes and `/api/...` parity remain untested. Use `/event`
for live notification and reconcile against session state after a
disconnect. This probe saw the stream end on server death and did not
establish event replay.

```sh
python3 scripts/spikes/opencode/probe.py crash --opencode "$OC"
```

```text
prompt_async HTTP 204
event stream after SIGKILL: EOF in 0.018s
old session listed True
resumed session idle, message roles ['user', 'assistant', 'user', 'assistant']
```

## 7. Abort

**Untested: no key.** The time from `POST /session/{id}/abort` to idle
and the state of the daemon lease after a real provider cancellation
were untested. The SIGKILL scenario does not establish abort semantics.

```sh
if [ -z "${ANTHROPIC_API_KEY:-}" ] && [ -z "${OPENAI_API_KEY:-}" ]; then
  printf '%s\n' 'untested: no key'
fi
```

```text
untested: no key
```

## 8. Billing guard

**Untested: no key.** This run has no observed real-provider identifier
or field from `GET /session/{id}` for PL-85. The provider selection in a
prompt does not establish credential provenance.

```sh
if [ -z "${ANTHROPIC_API_KEY:-}" ] && [ -z "${OPENAI_API_KEY:-}" ]; then
  printf '%s\n' 'untested: no key'
fi
```

```text
untested: no key
```

## Recommendation

Start PL-88 against the classic surface with a narrow version gate.
Pin exactly `1.19.6` initially and treat `>=1.19.6,<1.20.0` as the
candidate range for later validation of each patch. Implement bounded
permission handling and SSE reconnect with session reconciliation first.
Keep the per-role server count bounded and measure process-tree memory
on the deployment host before choosing a default. Run with an API key
before enabling paid unattended work and verify the billing guard
independently of the requested model.

Still untested are real providers, pending permission rejection and
scoped edit and shell rules, real context recall and token usage,
version-upgrade recovery, durable event replay, the `/api/...` surface,
abort latency and lease cleanup, and the reported billing-provider field.
