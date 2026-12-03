# Work loop UI contract

Both routes use the owner UI cookie or a paired device cookie.
`?project=` selects a hosted project, defaulting to the first.
A role bearer receives HTTP 403 `wrong_credential`, and a request without
either cookie receives HTTP 401 `no_ui_cookie`. Errors use the usual
`{"ok":false,"error":{"code":"…","rule":"…","next":"…"}}` envelope.

## Needs you

`GET /v1/needs-you` returns the inbox object directly. Keys in order are
`approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`,
`questions`, and `stuck_sessions`. The last key is always present and its
empty value is `[]`. Items sort by `stopped_at` ascending, then by session ID.

When the daemon cannot read stuck sessions, `stuck_sessions` is JSON `null`
(WO-31, DN-104). The response is still HTTP 200, and the other keys keep
their values and order. `null` means the list is unknown, not empty. Show
that stuck sessions could not be loaded and keep the rest of the inbox. Do not
read `null` as `[]`. A successful read keeps the bytes above, `[]` when empty.

An item from `stuck_sessions`:

```json
{
  "id": "sess-01",
  "kind": "stuck_session",
  "project": "default",
  "session_id": "sess-01",
  "identity": "builder-laptop",
  "role": "builder",
  "harness": "claude-code",
  "machine": "laptop",
  "step_id": "step-01",
  "record_id": "default#rec-01",
  "reason": "no_progress",
  "continues": 3,
  "stopped_at": "2026-12-03T11:24:00Z",
  "last_call_at": "2026-12-03T11:23:00Z",
  "evidence": "3 continues without progress; step step-01; last call at 2026-12-03T11:23:00Z."
}
```

The item represents a live session with a recorded `stopped/no_progress`
decision. Step and record IDs are JSON null when the event captured no lease,
including older events that stored neither ID. The item clears once the
recorded step loses its lease, the session goes inactive or its identity is
revoked, the loop changes state or reason, or a later claim, submit,
verify, or heartbeat records progress. Queue exhaustion, used-up idle time,
task limits, and daemon unavailability produce no stuck item.

The daemon builds the evidence from the counter, up to 64 characters of
the leased step ID, and the last tool call timestamp. Display it as text.
Timestamps are UTC strings. `id` and `session_id` identify the same session.

## Agents

`GET /v1/agents` includes `loop` under each session in
`identities[].projects[].sessions[]`:

```json
{"state":"stopped","reason":"no_progress","tasks":2,"continues":3,"idle_used_secs":0}
```

- `state` is `working`, `waiting`, or `stopped`.
- `reason` is `""`, `queue_empty`, `idle_expired`, `task_limit`, or
  `no_progress`. A daemon outage allows the hook to stop without committing a
  reason, so `daemon_down` is a decision reason that this route never emits.
- `tasks` counts session submits. `continues` is the recorded number of
  continues without progress. `idle_used_secs` counts time spent in
  `wait_for_work`.
- With no loop row, the daemon returns `working`, empty reason, zero
  continues, and zero idle seconds. The task count still comes from events.
