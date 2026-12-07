# ACP getting started

Milestone 1 talks ACP v1 JSON-RPC over stdio to a process the runner owns.
The peer covered by tests is the scripted fixture shipped with the runner
sources. No real ACP agent, provider key, or paid call is qualified.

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
  stops. The token is not an argument, an ACP field, or a child variable
  (`E-RUN-147`). The fixture records the message and does not launch
  `hboard`. A live MCP session is not verified.
- `session/prompt` and `session/update` notifications are read with a frame
  limit. Invalid JSON, a frame that is too large, end of stream, and a
  response that exceeds the wait are `E-RUN-142`.
- `session/request_permission` selects a reject option when one is offered.
  If none is offered, the client cancels the request (`E-RUN-143`). It never
  selects an allow option by default.
- `session/cancel` is sent on interrupt and when `max_seconds` elapses.
  The local turn then ends with `E-RUN-144`. That is not evidence the model
  stopped.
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
```

`env` is optional. When it is omitted, the allowlist is `PATH`, `HOME`,
`LANG`, and `TERM`. A listed name is copied only when it is set on the
runner.

## Not verified

- Any real agent, including OpenCode ACP, Claude, and Codex.
- Whether cancel stops the model or undoes tool effects.
- Authentication, provider billing, and a live `hboard` MCP session. The
  env file is the delivery path; no scripted test speaks MCP or calls a
  daemon.
- Whether a real agent's own subprocesses stay in the process group.
- PL-110 phase 2, which still waits for an owner key and a spend cap.
