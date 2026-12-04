# Organization UI contract

Use the `hboard_ui` owner cookie or a paired-device cookie for Settings, Agents, record detail, and Needs you. A role bearer gets HTTP 403 `wrong_credential`. A missing owner cookie gets HTTP 401 `no_ui_cookie`. A peer outside loopback and the tailnet gets HTTP 403 `source_not_allowed`. Credential errors use `{"ok":false,"error":{"code","rule","next"}}`.

## Settings

`GET /v1/settings` returns the existing settings object with the following fields. This example projects the organization fields from the response.

```json
{
  "projects": [
    {"name":"org","inherited_by":[{"project":"web","kinds":["persona","design"]}]},
    {"name":"web","inherits":[{"from":"org","kinds":["persona","design"]}]}
  ],
  "roles_library":{"path":null,"roles":["builder","reviewer"]}
}
```

Empty project lists of inheritance rules or consumers are omitted. Each impact row carries the kinds from that consumer's rule. `roles_library` is null when no library is configured. Its path is null when the directory is outside the daemon data directory or cannot be resolved. Names are sorted and come from the configured `<roles_library>/roles.yaml`.

## Agents

`GET /v1/agents/all` returns one row per enrolled identity across hosted projects. `GET /v1/agents?project=web` continues to supply the selected project's role descriptions and role health. Uptime, usage, token and host fields, and role text editing, are in [the agent telemetry contract](AGENT_TELEMETRY_CONTRACT.md).

```json
{
  "identities": [{
    "id":"agent-1",
    "machines":[{"name":"laptop","created_at":"2026-12-03T09:00:00Z","last_seen_at":"2026-12-03T09:07:00Z","revoked_at":null}],
    "projects":[{
      "project":"web","role":"builder","unknown_role":false,
      "sessions":[{
        "id":"sess-1","harness":"codex","model":"gpt-5","model_family":"openai",
        "machine":"laptop","started_at":"2026-12-03T09:01:00Z","last_seen_at":"2026-12-03T09:07:00Z",
        "health":"active","loop":{"state":"working","reason":"","tasks":0,"continues":0,"idle_used_secs":0}
      }]
    },{"project":"org","role":"reviewer","unknown_role":false,"sessions":[]}],
    "total_live_sessions":1
  }]
}
```

Identities are sorted by ID and machine names are deduplicated and sorted within each identity. Project memberships follow daemon order. Sessions and memberships retain the per-project fields, including `unknown_role` and session health (`active`, `quiet`, or `at_risk`). The total counts the sessions in the memberships. A store read failure returns HTTP 500 `store`.

## Record detail and approvals

`GET /v1/records/org%23rec-1?project=org` adds `inherited_by` alongside `record`, `steps`, `verdicts`, and `drifted`. Missing records return HTTP 404 `{"error":"not found"}`.

```json
{"inherited_by":[{"project":"web","kinds":["persona"]}]}
```

`GET /v1/needs-you?project=org` adds the same optional field to each matching approval. Example approval projection inside `approvals`:

```json
{"id":"appr-1","inherited_by":[{"project":"web","kinds":["persona"]}],"state":"pending"}
```

The field is omitted if no project inherits the record's kind. Each row lists the full configured rule for the matching consumer.

## Canon preview

`GET /v1/canon/preview?project=web&task=web%23rec-1` accepts the owner credential or a builder bearer scoped to the selected project. Inherited entries carry `source_project` in both `extracts` and `dropped`. Local entries omit it. Frozen previews return the selection stored at claim. The following example projects the new fields.

```json
{
  "record_id":"web#rec-1","frozen":false,
  "canon":{
    "extracts":[{"doc_id":"org#rec-1","source_project":"org","kind":"persona","revision_id":"rev-1"}],
    "warnings":[{"source_project":"research","code":"source_unavailable"}]
  }
}
```

`warnings` is omitted when empty. `source_unavailable` means the source engine is absent. `source_unreadable` means its hosted store failed to read. The existing preview errors still apply, including `not_found` for a missing item and `not_canon_item` for a record other than a task or epic.

An override is filed as an ordinary product proposal in the consuming project. In the proposal's `fields.links` send `[{"type":"overrides","target":"org#rec-1"}]`. Targets outside declared sources and kinds are refused with `invalid_override`. The override takes effect when the new revision is approved.
