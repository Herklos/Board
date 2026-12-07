# ACP getting started

Milestone 1 talks ACP v1 JSON-RPC over stdio to a process the runner owns.
The peer covered by tests is the scripted fixture shipped with the runner
sources. One real ACP agent was exercised under an operator spend guard,
as recorded in [PL-110 phase 2](notes/PL-110-phase2-real-agent.md) and
[phase 2b](notes/PL-110-phase2b.md). Those runs do not qualify unattended
paid work.

## What is verified

- The child starts with a cleared environment. Only the role allowlist is
  copied. The default is `PATH`, `HOME`, `LANG`, and `TERM`. An interpreter
  stub may add its own locale variables. A name that is not listed is not
  copied (`E-RUN-148`).
- `initialize` offers protocol version 1 and advertises no file or terminal
  capabilities. Any other negotiated version is an error (`E-RUN-142`).
- `session/new` sends one `hboard` MCP server entry with arguments `mcp`,
  `--env-file`, and an absolute path, plus an empty `env` array. The runner
  writes `HBOARD_TOKEN`, `HBOARD_URL`, and `HBOARD_PROJECT` to that file
  (mode 0600, parent directory mode 0700) and deletes it when the child
  stops. `HBOARD_TOKEN` in that file is the role's enrolled agent token,
  read from the variable named by `agent_token_env`. It is not the runner
  queue token. The runner does not mint tokens (`E-RUN-149`, DN-390).
  The token is not an argument, an ACP field, or a child variable
  (`E-RUN-147`). The fixture records the message and does not launch
  `hboard`. One live MCP session is recorded in phase 2b.
- `session/prompt` and `session/update` notifications are read with a frame
  limit. Invalid JSON, a frame that is too large, end of stream, and a
  response that exceeds the wait are `E-RUN-142`.
- `session/request_permission` selects a reject option when one is offered.
  If none is offered, the client cancels the request (`E-RUN-143`). It never
  selects an allow option by default.
- `session/cancel` is sent on interrupt and when `max_seconds` elapses.
  The local turn then ends with `E-RUN-144`. Phase 2b sent cancel during
  one in-flight generation: the client stopped, and the counting proxy
  closed the upstream socket. That call returned no measured provider cost.
- Stop puts the child in its own process group, signals that group, waits,
  then signals it again to force it down. The group id has to be the child
  that was launched (`DN-380`). A scripted grandchild is reaped with the
  agent. That is not evidence a model stopped.
- `daily_starts`, `cooldown_seconds`, and `consecutive_failures` are the
  existing role limits. `max_seconds` uses the same 1–600 second range as
  OpenCode, and defaults to 600. For ACP, `daily_tokens` limits the
  observed context size, not daily spend or billed tokens. The latest
  `usage_update.used` for the session replaces the previous observation.
  If the agent reports no usage, this limit does not trip (`E-RUN-146`).
- Billing still requires `acknowledged_untested: true` (`E-RUN-023`). The
  adapter is unverified for unattended paid work.
- The role harness must be `acp`.
- `hboard-runner doctor` resolves the executable, runs `initialize` and
  `session/new` against that command, and prints one finding per line. The
  line names the runner. A failed dry run is `E-RUN-145`. On the scripted
  fixture, doctor also checks the credential file (`E-RUN-147`) and the
  reported environment (`E-RUN-148`).

## Configuration shape

`url` is still required by the shared adapter schema and is not contacted.
`command` is the executable. `args` are its arguments.

```yaml
adapters:
  script:
    url: http://127.0.0.1
    kind: acp
    billing: local
    command: python3
    args: ["path/to/fixture.py"]
    max_seconds: 60
projects:
  demo:
    builder:
      adapter: script
      harness: acp
      cwd: /absolute/project
      team: implementation
      model_family: local
      acknowledged_untested: true
      limits:
        daily_starts: 2
        cooldown_seconds: 30
        consecutive_failures: 3
      env: [PATH, HOME, LANG, TERM]
      agent_token_env: HBOARD_ROLE_TOKEN
```

`env` is optional. When it is omitted, the allowlist is `PATH`, `HOME`,
`LANG`, and `TERM`. A listed name is copied only when it is set on the
runner.

`agent_token_env` is required for an ACP role that starts a session. It
is the name of an environment variable, not the token. Enroll that token
yourself before `hboard runner run`, for example with `hboard enroll` for
the project and role, or `hboard token create --role <role> --machine
<machine> --project <project>`. Export it as the named variable. If the
field is absent, or the variable is missing or empty, the session does
not start (`E-RUN-149`). The message names the role and the variable.
Doctor reports the same fact and does not print the value. A malformed
name, or this field on an adapter that is not `acp`, is also `E-RUN-149`.

## Observed once on a real ACP agent

OpenCode `2.4.5`, model `grok-4.3`, through the runner's ACP adapter and a
loopback counting proxy. The proxy measured **$0.0676183** across 29
forwarded requests. Nothing was refused and the guard did not trip.

- `initialize` negotiated protocol version 1. `session/new` carried one
  `hboard` MCP entry (`mcp`, `--env-file`, an absolute path, empty `env`).
  A prompt completed. This is one agent and one model, not a qualification
  of Claude or Codex ACP.
- The agent started `hboard mcp`. OpenCode then rejected `tools/list`
  (`ttlMs` missing, `cacheScope` not `public` or `private`). No session
  joined and no step was claimed. The follow-up below accepted the list
  after `ttlMs` and `cacheScope` were present.
- One `session/request_permission` offered allow-once, allow-always, and
  reject-once. The client selected reject. The turn ended with
  `stopReason: cancelled`. No allow option was selected.
- `usage_update.used` was a snapshot: 10142 on the tool-search turn, then
  about 4035–4117 on short turns, including a later turn reporting less
  than the previous one. `daily_tokens` still compares against that
  snapshot. It is not a daily sum and it is not the proxy's dollar total.
  On the tool-search turn the same update's cost amount matched the proxy
  total at that moment.
- `session/cancel` at `max_seconds` produced `stopReason: cancelled`. Each
  such turn had already settled exactly one small proxy request. No long
  generation was in flight, so this does not show that a model stops
  mid-generation. The runner started another turn while the step stayed
  claimable.
- After stop, the launched process group had no remaining members.

## Observed on the follow-up

OpenCode `2.4.5` and `grok-4.3` again, same kind of loopback proxy.
Counter `measured_usd` ended at **$0.0230112** across 10 forwarded
requests. One of those was cut. `cost_usd` is **$0.5230112** because the
cut call contributed the proxy's unread-cost amount of $0.50. Nothing
was refused and the guard did not trip. Detail is in
[phase 2b](notes/PL-110-phase2b.md).

- The agent listed 12 HBoard tools and called `join` without a role.
  The session role was the enrolled builder role. `claim_next` leased
  the fixture step. `submit` with an empty commit returned `no_commit`
  three times. The queue token did not appear in the journals (count 0).
- `session/cancel` during that later essay stopped the client stream
  (`stopReason: cancelled`, no chunk after the cancel). The proxy logged
  a client disconnect and closed the upstream connection. No later
  request was forwarded. The cut call has no measured provider cost.
- With `agent_token_env` naming an unset variable, the runner printed
  `E-RUN-149` for role `builder` and did not start the agent. The proxy
  received no request from that case.

## Not verified

- Claude ACP and Codex ACP.
- Provider-console billing. The figures above are the counting proxy only.
- That a provider stops generating before the socket close. Phase 2b
  shows the close and the missing measured cost, not an invoice.
- That cancel undoes tool effects that already happened.
- Any agent other than the one version and model named above.
