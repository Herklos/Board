# Agent telemetry and role text

Daemon contract for the Agents page. Every key below is a pure addition to
`GET /v1/agents` and `GET /v1/agents/all`; no existing key was renamed,
removed or retyped. A reader that ignores the new keys keeps working.

Presence, usage and host telemetry are advisory. Presence and call counts come from the daemon's own
clock and the calls it received. Token totals, `os`, `arch` and
`harness_version` are reported by the harness and can be wrong or invented.
The daemon never stores a prompt, a tool argument, file contents or an IP
address for telemetry.

## Per agent identity

Each element of `identities` (project view and all-projects view) gains:

| Key | Type | Meaning |
| --- | --- | --- |
| `uptime` | object | Always present. See below. |
| `usage` | object | Always present. See below. |
| `tokens` | object | Present only when a harness reported tokens for one of the agent's sessions. |

In `GET /v1/agents/all` the intervals of the same identity from several
projects are merged, and `usage` and `tokens` are summed.

### `uptime`

```json
{
  "current_since": "2026-12-04T10:00:00Z",
  "up_secs_24h": 3600,
  "up_secs_7d": 90000,
  "up_secs_30d": 400000,
  "intervals": [{"from": "2026-12-03T08:00:00Z", "to": "2026-12-03T12:30:00Z"},
                {"from": "2026-12-04T10:00:00Z", "to": null}]
}
```

- An agent is up while at least one of its sessions is up. Overlapping
  sessions count once.
- `current_since` is the start of the open interval, or `null` when the agent
  is down. The open interval is the one whose `to` is `null`.
- `up_secs_*` are seconds up inside the trailing window, clipped to now.
- `intervals` lists the intervals that overlap the last 30 days, oldest
  first, at most 200 (the oldest are dropped). `from` is the true start even
  when it is older than 30 days.
- A session is up from `joined_at` until it expires. It expires after the
  inactivity window (`inactivity_minutes`) without a call, and the interval
  ends at its last call, not at the moment the sweeper noticed. A later call
  opens a new interval.
- When the daemon starts, every session still marked up is closed at its
  last call. Time while the daemon was down is not counted. The next call
  from the harness opens a new interval.
- A revoked agent stops counting at `revoked_at`.
- History is kept for 90 days, then pruned at startup and once a day by the
  sweeper. The newest event of each session is always kept.

There is no leave call, so a session ends only by going silent.

### `usage`

```json
{"calls_24h": 12, "calls_7d": 340, "submits_7d": 9,
 "by_tool": {"claim_next": 40, "list_items": 250, "submit": 9}}
```

- Counts are authenticated tool calls to `POST /v1/call/{tool}`, including
  calls the engine refused. `wait_for_work` counts once per request.
- Only the fixed tool names are counted; an invented name is not.
- Windows are hour aligned: `calls_24h` is the current UTC hour plus the 23
  before it, `calls_7d` the current hour plus the 167 before it.
- `submits_7d` counts `submit` calls in the 7 day window, accepted or not.
- `by_tool` covers the same 7 day window. Tools with no calls are absent.
- Rollup rows are kept for 30 days.

Counts are held in memory and written by the sweeper, by the agents
endpoints before they answer, and at graceful shutdown. A killed daemon can
lose up to one sweeper interval of counts.

### `tokens`

```json
{"input": 12000, "output": 3400}
```

The sum, over the agent's sessions, of what harnesses reported. Either key
can be absent when only the other was reported. The whole object is absent,
never zero-filled, when nothing was reported. A session's total is the last
value its harness sent; it replaces the previous one.

## Per project membership

Each `projects[]` entry appends `allowed_domains`, a sorted array of domain
names. This is the token's authoritative scope in that project. A named
identity with several projects has one scope per project. A deleted catalog
entry stays visible here so owners can identify stale token authority.

A join may request a nonempty `domains` array. The shim uses a nonempty
`HBOARD_DOMAINS` comma list as that request, trimming spaces, collapsing
duplicates and preserving case. Without a request, the daemon uses the
whole allowed set. It refuses names absent from the catalog with
`unknown_domain`, and configured names outside the allowed set with
`domain_not_allowed`. The latter error lists the denied and allowed names.
The daemon records a successful join's effective set. PL-98 will apply it to
claims and item permissions.

## Per session

Each element of `projects[].sessions` gains these keys after the original
ones:

| Key | Type | Meaning |
| --- | --- | --- |
| `calls` | integer | Calls counted for this session. Always present. |
| `tokens` | object | As above, for this session. Absent when not reported. |
| `os` | string | Reported at join. Absent when not reported. |
| `arch` | string | Reported at join. Absent when not reported. |
| `harness_version` | string | Reported at join. Absent when not reported. |
| `domains` | array of strings | Sorted effective scope recorded by the daemon at join. Sessions created before migration 19 have an empty array. |

## Per machine

Each element of `machines` keeps `name`, `created_at`, `last_seen_at` and
`revoked_at`, and gains `os`, `arch` and `harness_version` when any session
of that agent reported them. Per field, the most recently joined session
that reported it wins. The machine name stays the key.

Show these strings as text. They are length capped (64 characters) and
reduced to letters, digits, space and `. _ - + / : ( ) ~`.

## What a harness sends

All fields are optional. Send them in the JSON body of the call. The MCP
shim passes them through when the model supplies them.

| Call | Field | Type | Rule |
| --- | --- | --- | --- |
| `join` | `os` | string | Free text such as `Linux 6.8`. At most 64 characters after cleaning. |
| `join` | `arch` | string | For example `x86_64`, `arm64`. |
| `join` | `harness_version` | string | For example `2.1.0`. |
| `join`, `heartbeat` | `tokens_input` | integer | Cumulative input tokens for the session, 0 to 10^12. |
| `join`, `heartbeat` | `tokens_output` | integer | Cumulative output tokens, same range. |

Values of the wrong type, negative numbers, numbers above the cap and strings
that clean to nothing are ignored, not stored and not an error. A heartbeat
accepts only the token fields; host details belong to the join. Tokens on a
heartbeat are stored even if the heartbeat itself is refused (for example
`no_step`).

## Role text

`GET /v1/roles/{name}` (owner credential) returns the role with owner text
applied:

```json
{"name": "builder", "title": "Lead builder", "description": "Ships the work.",
 "tools": ["read", "write", "shell"], "reads": [], "writes": ["task"],
 "independent_of": null, "teams": ["implementation"],
 "live_session_count": 1, "health": {"missing_description": false, "no_live_session": false},
 "sources": {"title": "override", "description": "config"},
 "editable_fields": ["title", "description"], "restart_required": false}
```

`?project=` picks the project whose config defines the role; without it the
first project that has the role answers. Unknown role: 404 `role_not_found`.

`sources.title` and `sources.description` are `config` or `override`.
Each entry of `roles` in `GET /v1/agents` gains the same `sources` object
and shows the same effective `title` and `description`.

`PATCH /v1/roles/{name}` follows the rules of `PATCH /v1/settings` (see
[the settings contract](SETTINGS_UI_CONTRACT.md)): an owner credential, an
accepted `Origin` and an `Idempotency-Key` of 1 to 128 characters. The body
is a nonempty JSON object with `title` and/or `description`. A string sets
the override; `null` removes it and the config text applies again.

| Field | Rule |
| --- | --- |
| `title` | 1 to 120 characters after trimming. |
| `description` | 0 to 400 characters. An empty string is allowed and shows as blank. |

Control characters other than newline and tab are refused. Success returns
`{"ok": true, "restart_required": false, "role": {...effective view...}}`.
The edit shows at once; it is display text and no restart is needed. It is
stored in `settings.db` next to the timing overrides, per role name, so it
applies in every project that has the role.

| HTTP status | Error code | Meaning |
| --- | --- | --- |
| 400 | `bad_idempotency_key` | Supply a nonblank key within the length limit. |
| 400 | `invalid_json` | The body is not JSON. |
| 400 | `invalid_role_object` | Send a nonempty object. |
| 404 | `role_not_found` | No hosted project defines this role. |
| 422 | `role_field_not_editable` | The key is not `title` or `description`. |
| 422 | `role_field_type` | Send a string or null. |
| 422 | `role_field_length` | Over the cap, or a blank title. |
| 422 | `role_field_invalid` | The text has a control character. |
| 409 | `idempotency_conflict` | This key was used for a different body or role. |

`tools`, `reads`, `writes`, `independent_of` and `teams` are an access
boundary. They change through the project config and a daemon restart, never
through this route; naming one returns `role_field_not_editable` with the
field in `error.key`. Any other unknown key gets the same code. The whole
request is refused if any field is refused. A replay of a successful request
is accepted without a second audit row. Every changed field is audited with
the actor, time, role, field, old value and new value.

## Where it shows

Added keys, by endpoint: `GET /v1/agents`, `GET /v1/agents/all` (identity
`uptime`, `usage`, `tokens`; machine `os`, `arch`, `harness_version`; session
`calls`, `tokens`, `os`, `arch`, `harness_version`; role `sources`),
`GET /v1/roles/{name}` and `PATCH /v1/roles/{name}` (new).
