# Owner domain API

These GET routes use the usual owner credential and peer rules. An agent bearer
receives HTTP 403 `wrong_credential`. A missing owner credential receives HTTP
401 `no_ui_cookie`. Project-scoped routes accept `project=<name>` and use the
daemon's default project if it is omitted or does not select a hosted project.

## Domain catalog

`GET /v1/domains?project=<name>` returns `default_domain` and `domains`, in the
order the definitions appear in `.hboard/domains.yaml`. Without that file the
catalog has one built-in `default` entry with live counts. A configured domain
with no members has zero for each count.

Each entry has `name`, `title`, `summary`, `icon`, `workflows`, `ready`,
`done`, `skills`, `grants`, `mcp`, `credentials` and five count fields.
Render `title`, `summary`, `ready` and `done` as text. The catalog validator
caps each at 400 characters and rejects control characters. `icon` names a glyph
from the validator's closed list. `skills` maps each configured role to a skill
directory. `grants` has the arrays `tools`, `reads` and `writes`. `workflows`,
`mcp` and `credentials` are arrays of names. Credentials come from the validated
catalog name list, with no lookup into the environment or harness.

| Count | Definition |
| --- | --- |
| `items_total` | All member records of any kind |
| `items_open` | Members whose record status is outside `done`, `failed`, `withdrawn`, `approved`, `rejected`, `released`, `landed` and `superseded` |
| `waiting_approvals` | Pending approval rows attached through their steps, plus record-targeted hold rows. An item with both contributes twice. |
| `sessions_live` | Distinct sessions of current, unrevoked identities with a call newer than the inactivity cutoff and an unexpired step lease on a member record. An idle session without a lease contributes zero. One session can count in several domains. |
| `papercuts_open` | Open member records of kind `papercut`, using the same status rule as `items_open` |

SQLite groups these counts by membership in one statement. Counts across
domains can overlap.

## Filtered reads

Add one optional `domain=<name>` to any of these routes. The name is
case-sensitive. A record matches if any membership equals that name. A known
domain with no applicable records returns the usual empty arrays. Choosing
a domain does not change board permissions or workflow transitions.

| GET route | Other parameters | Response |
| --- | --- | --- |
| `/v1/board` | `project`, `limit`, `after` | `records` array with the existing card fields and `domains` |
| `/v1/needs-you` | `project` | `approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`, `questions`, `stuck_sessions` |
| `/v1/needs-you/all` | None | `projects` and `totals`, as in the [aggregate inbox contract](NEEDS_YOU_ALL_UI_CONTRACT.md) |
| `/v1/roadmap` | `project`, `limit`, `after` | `now`, `next` and `later` phase arrays with nested `epics` |
| `/v1/documents` | `project`, `kind` | `documents` array of `digest`, `id`, `kind`, `revision_id`, `status`, `title` and `domains`. Includes product decisions. |
| `/v1/releases` | `project`, `limit`, `after` | `releases` array with the existing release fields and matching task and epic references in `content` |
| `/v1/owner/questions` | `project` | `ok` and `questions` with the same passed-question entries as Needs you |

`domains` lists all memberships for a returned record, in lexical order.
The new field is last in documents, roadmap phases and epics, and embedded
inbox records. The synthetic orphan-epic group has no memberships of its own.
Board cards and full waiting spec rows already carried the field.

Inbox sections match the associated record. Team holds and other entries
without an associated member record are excluded. The all-project route
validates a domain across hosted projects. Healthy projects without that
definition keep an empty slot. Unavailable projects keep a `store_error`
slot. Totals sum the returned arrays in healthy slots. In the roadmap and
releases, progress and content lists use the matching records. Unpaged
roadmaps group epics without a matching parent phase under the synthetic
Later group. Roadmap completion and release checklist state retain their
existing business rules.

`limit` is a positive integer. Supplying `limit` or `after` includes
`next_after` in the response. A null cursor means there is no next page.
Reuse a cursor with the same route, project and domain. Domain membership
is selected in SQL before paging.

HTTP 400 `invalid_domain_filter` means the request repeated `domain` or sent
a comma list. HTTP 404 `unknown_domain` means no definition was found and its
`error.rule` reads `Unknown domain. Edit .hboard/domains.yaml to define it.`
Both errors have `ok: false` and an `error` object with `code` and `rule`.
Pagination continues to use `bad_limit`, `bad_cursor` and
`wrong_project_cursor`.

## Examples from the daemon test

Catalog response excerpt with the first domain retained.

```json
{
  "default_domain": "code",
  "domains": [
    {
      "credentials": [
        "BUILD_CREDENTIAL_NAME"
      ],
      "done": "Tests pass and the validator can reproduce the evidence.",
      "grants": {
        "reads": [
          "spec_row",
          "task",
          "decision"
        ],
        "tools": [
          "read",
          "write",
          "shell",
          "test"
        ],
        "writes": [
          "task"
        ]
      },
      "icon": "code",
      "items_open": 6,
      "items_total": 6,
      "mcp": [
        "hboard"
      ],
      "name": "code",
      "papercuts_open": 0,
      "ready": "The spec and acceptance criteria are approved.",
      "sessions_live": 0,
      "skills": {
        "executor": "build",
        "manager": "plan",
        "validator": "verify"
      },
      "summary": "Build and maintain the product.",
      "title": "<script>alert(1)</script>",
      "waiting_approvals": 2,
      "workflows": [
        "coding-task",
        "spec-change"
      ]
    }
  ]
}
```

Complete response for `GET /v1/needs-you?project=catalog&domain=growth` in
the same run.

```json
{
  "approvals": [],
  "needs_check": [],
  "holds": [],
  "waiting_spec_rows": [],
  "drift": [],
  "questions": [],
  "stuck_sessions": []
}
```

## What is not here yet

- Session domain scope (PL-99).
- Usage per domain (PL-101).
- Goals and memory (PL-102).
