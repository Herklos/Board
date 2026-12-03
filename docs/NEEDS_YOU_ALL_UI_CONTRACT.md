# Needs you across projects

`GET /v1/needs-you/all` uses the same owner credentials and peer rules as
the per-project inbox. A role bearer without owner credentials receives
HTTP 403 `wrong_credential`. A missing owner credential receives HTTP 401
`no_ui_cookie`. The route has no project selector and returns HTTP 200
when some projects fail.

```json
{
  "projects": [
    {
      "project": "work",
      "approvals": [],
      "needs_check": [],
      "holds": [{"project":"work","target":"work#1","reason":"Review","who":"person","since":"2026-01-01T00:00:00Z"}],
      "waiting_spec_rows": [],
      "drift": [],
      "questions": [],
      "stuck_sessions": null
    },
    {"project":"scratch","error":"store_error"}
  ],
  "totals": {"approvals":0,"needs_check":0,"holds":1,"waiting_spec_rows":0,"drift":0,"questions":0,"stuck_sessions":0}
}
```

Project slots follow daemon configuration order. Each healthy slot has all
seven sections of its per-project inbox, in their original item order.
The aggregate adds `project` to needs-check steps, holds and drift items
because those projections lack a top-level project. Approvals, spec rows,
questions and stuck sessions already have it. Every other item field is
copied, including optional planning diffs and inheritance information.

A project the daemon omitted at startup or whose inbox query fails has
only `project` and `error: "store_error"`. The per-project route keeps
its existing partial-read behavior. A failed stuck-session read remains
`null` in an otherwise healthy slot, as in the
[work loop contract](LOOP_UI_CONTRACT.md).

Totals count items in successful arrays. Failed slots and `null` make
no contribution. A zero sum alongside a failure does not establish that
the failed project has no waiting items.

Poll this route at the usual inbox interval. It runs one existing batched
inbox projection per hosted project and serves fresh data on every call.
Send decisions through the existing routes with the item's
`?project=<name>` and the original approval fingerprint.
