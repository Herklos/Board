# ACP getting started

Milestone 1 talks ACP v1 JSON-RPC over stdio to a process the runner owns.
The peer covered by tests is the scripted fixture shipped with the runner
sources. No real ACP agent, provider key, or paid call is qualified.

## What is verified

- The child starts with a cleared environment. Only `PATH` is copied. An
  interpreter stub may add its own locale variables; credentials are not
  copied.
- `initialize` offers protocol version 1 and advertises no file or terminal
  capabilities. Any other negotiated version is an error (`E-RUN-142`).
- `session/new` sends one `hboard` MCP server entry with arguments `mcp`
  and an empty `env` array. The fixture does not launch `hboard`. Real MCP
  delivery is not verified.
- `session/prompt` and `session/update` notifications are read with a frame
  limit. Invalid JSON, a frame that is too large, end of stream, and a
  response that exceeds the wait are `E-RUN-142`.
- `session/request_permission` selects a reject option when one is offered.
  If none is offered, the client cancels the request (`E-RUN-143`). It never
  selects an allow option by default.
- `session/cancel` is sent on interrupt and when `max_seconds` elapses.
  The local turn then ends with `E-RUN-144`. That is not evidence the model
  stopped.
- Closing stdin, waiting briefly, then killing and reaping applies only to
  the owned child.
- `daily_starts`, `cooldown_seconds`, and `consecutive_failures` are the
  existing role limits. `max_seconds` uses the same 1–600 second range as
  OpenCode, and defaults to 600. For ACP, `daily_tokens` limits the
  observed context size, not daily spend or billed tokens. The latest
  `usage_update.used` for the session replaces the previous observation.
  If the agent reports no usage, this limit does not trip (`E-RUN-146`).
- Billing still requires `acknowledged_untested: true` (`E-RUN-023`). The
  adapter is unverified for unattended paid work.
- The role harness must be `acp`.
- `hboard-runner doctor` resolves the executable, runs `initialize`, and
  prints one finding per line. A failed dry run is `E-RUN-145`.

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
```

## Not verified

- Any real agent, including OpenCode ACP, Claude, and Codex.
- Whether cancel stops the model or undoes tool effects.
- Authentication, provider billing, and a live `hboard` MCP session.
- PL-110 phase 2, which still waits for an owner key and a spend cap.
