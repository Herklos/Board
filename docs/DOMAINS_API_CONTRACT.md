# Owner domain API

These GET routes use the usual owner credential and peer rules. An agent bearer
receives HTTP 403 `wrong_credential`. A missing owner credential receives HTTP
401 `no_ui_cookie`. Project-scoped routes accept `project=<name>` and use the
daemon's default project if it is omitted or does not select a hosted project.

## Domain catalog

`GET /v1/domains?project=<name>` returns `default_domain` and `domains`, in the
order the definitions appear in the project’s domains.yaml file. The repository ships [an example catalog](../examples/hboard/domains.yaml). Without that file the
catalog has one built-in `default` entry with live counts. A configured domain
with no members has zero for each count.

Each entry has `name`, `title`, `summary`, `icon`, `workflows`, `ready`,
`done`, `skills`, `grants`, `mcp`, `credentials` and five count fields.
Render `title`, `summary`, `ready` and `done` as text. The catalog validator
caps each at 400 characters and rejects control characters. `icon` names a glyph
from the validator's closed list. `skills` maps each configured role to a skill
directory. `grants` has the arrays `tools`, `reads` and `writes`. The catalog
always returns the three arrays. In project configuration, an omitted
`grants` leaves the role cap unfiltered, and omitted lists inside a declared
`grants` block are empty. The `reads` array is documentation only. `workflows`,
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

Session reads remain role-based. An explicit claim returns `domain_not_held`
when the session does not hold every item domain. Automatic claims and peek
skip those steps.
An explicit claim also returns `domain_grant_denied` if the applicable
submit or verify grant check fails. Automatic claims and peek skip such steps
without counting them as held back. Submit and verify recheck the same grants.
Workflow `file` entries inherit the full source domain set and test the child
kind against the union of those grants. Evidence item `domains`, if present,
must match the inherited set; `invalid_domains` leaves the step and children
unchanged.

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
`error.rule` reads “Unknown domain. Edit .hboard/domains.yaml to define it.”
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
          "task",
          "spec_row"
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

`GET /v1/board` with `domain=code` (excerpt).

```json
{"records":[{"created_at":"2026-12-05T15:54:13Z","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Both\"}","frozen_digest":null,"hold_json":null,"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","links_json":"[\"catalog#fixtures\"]","project":"catalog","run_id":"run-f01e9a1787d93d80","status":"open","team":"implementation","updated_at":"2026-12-05T15:54:13Z","version":1,"workflow":"coding-task","domains":["code","product"]}]}
```

`GET /v1/needs-you/all` with `domain=code` (excerpt). The full response
includes an empty `plain` project slot and two holds in `catalog`:
`Code only` and `Both`. The excerpt shows only the `Both` hold; `totals`
still describes the full filtered response.

```json
{"projects":[{"approvals":[],"drift":[],"holds":[{"project":"catalog","reason":"Owner review","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"since":"2026-12-05T15:54:13Z","target":"catalog#rec-dbb1e708f89c14a6","who":"person"}],"needs_check":[],"project":"catalog","questions":[{"asked_by_session":"fixture-session","created_at":"2026-12-05T15:54:13Z","id":"question-both","kind":"question","project":"catalog","question":"Can this ship?","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"record_id":"catalog#rec-dbb1e708f89c14a6","state":"passed","step_id":"fixture-step"}],"stuck_sessions":[],"waiting_spec_rows":[]}],"totals":{"approvals":0,"drift":0,"holds":2,"needs_check":0,"questions":1,"stuck_sessions":0,"waiting_spec_rows":0}}
```

`GET /v1/roadmap` with `domain=code`.

```json
{"later":[{"epics":[{"blockers":[],"done":false,"goal":"epic","id":"catalog#epic","progress":{"done":0,"total":0},"status":"open","domains":["code","product"]}],"goal":"","horizon":"later","id":null,"order":0}],"next":[],"now":[{"epics":[],"goal":"roadmap_phase","horizon":"now","id":"catalog#roadmap_phase","order":0,"domains":["code","product"]}]}
```

`GET /v1/documents` with `domain=code`.

```json
{"documents":[{"digest":null,"id":"catalog#decision","kind":"decision","revision_id":null,"status":"pending","title":"decision","domains":["code","product"]}]}
```

`GET /v1/releases` with `domain=code`.

```json
{"releases":[{"checklist":{"done":0,"total":0},"content":{"epics":[],"tasks":[]},"id":"catalog#release","notes_ref":"","state":"","target_date":"","version":""}]}
```

`GET /v1/owner/questions` with `domain=code`.

```json
{"ok":true,"questions":[{"asked_by_session":"fixture-session","created_at":"2026-12-05T15:54:13Z","id":"question-both","kind":"question","project":"catalog","question":"Can this ship?","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"record_id":"catalog#rec-dbb1e708f89c14a6","state":"passed","step_id":"fixture-step"}]}
```

`GET /v1/domains/usage?project=<project>&domain=<name>` returns the selected
`domain` and `days`, keyed by UTC date for today and the previous 29 days.
Omitting `domain` selects the project's default. Each day has `runs` and a
`roles` map containing `calls`, `tokens_input`, and `tokens_output` for roles
with session telemetry. This is a read-only endpoint.

Calls count on the UTC day when made. Token counters are differences between
cumulative harness reports, counted on the UTC report day; a downward
correction can yield a negative daily change. Migration 20 places older
session totals on their UTC join date because their daily split is unknown.
Runs are grouped by their creation date and follow their item's stored domains. Each member
of a multi-domain set gets full credit, so summing across domains can
double-count. An empty stored session domain set counts under the project
default. No session or record identifiers are returned.

The local CLI exposes the same projection as
`hboard usage [--domain <name>] [--project <name>] [--url <url>]`.

## Validator metrics (PL-109)

`GET /v1/domains/validator-metrics?project=<project>&domain=<name>` and
`hboard validator-metrics [--domain <name>] [--project <name>] [--url <url>]`
return `domain`, `totals`, and 30 daily entries (`date`, `metrics`) for today
and the previous 29 UTC dates, oldest first. Both use the owner UI cookie.
Omit `domain` for the project default; an unknown domain returns 404
`unknown_domain`, and repeated or comma-separated domains return 400
`invalid_domain_filter`. An item contributes fully to each of its stored
domains; an item with no stored domains contributes to the project default.

Each metrics object contains `counts` and `reversal_rate`. The counts are
`verdicts`, `accepted`, `rejected`, `blocked`, `first_pass_acceptances`,
`productive_catches`, `reversals`, and `accepted_then_owner_rejected`.
Only recorded `verify` decisions are verdicts. First-pass acceptance means
the step had no prior rejection. An owner decline in a recorded approval or
gate decision counts once if a verification acceptance preceded it on the
same item; the decline date is used. There is no agent ranking or identity
in the response.

On a later acceptance of the same step, each pending rejection is a
reversal only if the submitted commit and evidence digest are known and
never changed in between. Any observed change makes it a productive catch,
even if a subsequent submission restores the original values. Both
classifications are credited on the UTC rejection date. The reversal rate
is reversals divided by all rejections in that domain and period, or zero
when there are no rejections.

New submissions persist a SHA-256 fingerprint of the stored, sanitized
evidence in the existing event history. Older submission events contain
the commit but not the evidence fingerprint: changed commits can establish
a catch, but equal commits cannot establish a reversal. Missing fingerprints
are not reconstructed from mutable step payloads. There is no schema
migration. No raw evidence, fingerprints, commit IDs, or credentials are
returned by this endpoint. Metrics do not drive workflow or permissions.

## Goals and memory (PL-102)

Use `POST /v1/documents` or the existing `propose_document` tool with
`kind: goal` or `kind: memory`, a body, a string `fields.title`, and
optional `domains` on new documents. The project default applies when
domains are omitted. Revisions retain their memberships. Agent proposals
and submissions require the role and domain write grants. Sessions missing
a record domain receive `domain_not_held` on explicit reads and are
filtered out of list results. Existing kinds retain their read behavior.

Memory document and MCP reads serve approved revisions only. An initial
draft is absent from board, document and MCP lists. The approval inbox
shows workflow metadata. Pending updates leave the last approved content
visible. Approval summaries omit memory content.

Task claims and subsequent validation receive the same frozen memory
extracts through canon. Eligible memory belongs to the project and has
all its domains on the task or epic. Sections use the existing deterministic
canon budget. Owner previews use the same selector. Builder-token previews
omit memory because they have no session domain scope.

## Runner queue

Create a read-only queue credential with
`hboard token create --role runner --machine <name>`. Scope it with
`--project <project>` and `--domain <name>` as needed. This does not
configure a harness. To revoke it, use
`hboard token revoke --role runner --machine <name>`.

`GET /v1/runner/queue` requires `project`, `role`, and `team`. The optional
`domains` is a comma-separated list that scopes the hypothetical session;
the token must allow each domain. `harness` and `model_family` use the
same defaults as `join`. Supply a model family if `join` cannot infer it.
Without a held lease, the harness name does not affect the cap, which is
evaluated over the session's leases.

A successful response contains only `count` and `version`. Pass that version
as `since` with `wait` in seconds (at most 60) to wait for a change or timeout.
A concurrent request over the 32-wait limit gets `runner_wait_limit`. A
revoked token gets `bad_token`.

## Where memory notes can appear

Each explicit HTTP method and MCP tool has a row, including experimental
tools. Implicit HEAD follows GET policy without a body. The
`pl102b_inventory` test compares router and tool registrations with the table.
“Inventory” marks a classification based on response shape without a dedicated
non-disclosure fixture.

The only owner read of a memory draft is an explicit preview by approval ID.
It serves only the revision captured for the pending approval, without history
or other drafts. The inbox carries references and a redacted summary.
Withdrawing a record does not revoke a published revision.

There is no search or export HTTP route, nor a `canon` or `get_canon` MCP
tool. Canon is exposed through HTTP preview and work-record tool responses.
`doctor` checks snapshots and daemon state without returning note bodies.

<!-- Legacy inventory delimiter consumed by the registration coverage test: ## Où une note memory peut apparaître -->
| Surface | Returns record content? | Test |
| --- | --- | --- |
| `CLI hboard doctor` | No — diagnostic | Inventory |
| `CLI hboard export` | Yes — exported corpus and evidence | PL-102b (`pl96_domains`, CLI process and files) |
| `CLI hboard export evals` | Yes — evaluation examples | PL-102 (function, not CLI) |
| `HTTP GET /` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /app` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /app/` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /app/{*path}` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /favicon.ico` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /login` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /pair` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/about` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/agents` | No — metadata or aggregates | Inventory |
| `HTTP GET /v1/agents/all` | No — metadata or aggregates | Inventory |
| `HTTP GET /v1/approvals/{id}/memory` | Yes — draft for the open approval only | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/board` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/canon/preview` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/documents` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/documents/{id}` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/documents/{id}/revisions` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/domain-templates` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/domains` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/domains/usage` | No — metadata or aggregates | Inventory |
| `HTTP GET /v1/domains/validator-metrics` | No — metadata or aggregates | Inventory |
| `HTTP GET /v1/events` | Yes — events without submission or memory snapshot fingerprints | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/needs-you` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/needs-you/all` | Yes — aggregated inbox, redacted summaries | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/owner/devices` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/owner/questions` | Yes — questions escalated to the owner | PL-102b (`pl96_domains`, collection response) |
| `HTTP GET /v1/owner/tokens` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/records/{id}` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP GET /v1/releases` | Yes — releases only | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/releases/{id}` | Yes — requires a release record | PL-102b: 404 for a memory ID |
| `HTTP GET /v1/roadmap` | Yes — planning content | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/roles/{name}` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/settings` | No — configuration, authentication, or static content | Inventory |
| `HTTP GET /v1/status` | No — metadata or aggregates | Inventory |
| `HTTP GET /v1/tags` | No — metadata or aggregates | Inventory |
| `HTTP PATCH /v1/roles/{name}` | No — configuration, authentication, or static content | Inventory |
| `HTTP PATCH /v1/settings` | No — configuration, authentication, or static content | Inventory |
| `HTTP PATCH /v1/settings/address` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /login` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /logout` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /pair` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/approvals/{id}/decide` | No — ID and decision states | PL-102b (`pl96_domains`) |
| `HTTP POST /v1/call/{tool}` | Depends on the tool (see MCP rows) | Depends on the tool |
| `HTTP POST /v1/documents` | Yes — projection, canon, or events | PL-102 (partial) |
| `HTTP POST /v1/domain-templates/{id}/activate` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/domain-templates/{id}/deactivate` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/domain-templates/{id}/preview` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/documents/{id}/drift` | No — ID and resolution choice | Inventory |
| `HTTP POST /v1/holds/{target}/release` | No — workflow transition | Inventory |
| `HTTP POST /v1/holds/{target}/reopen` | No — workflow transition | Inventory |
| `HTTP POST /v1/holds/{target}/withdraw` | No — workflow transition | PL-102b (`pl96_domains`) |
| `HTTP POST /v1/loop/commit` | No — acknowledgement | Inventory |
| `HTTP POST /v1/loop/policy` | No — loop settings | Inventory |
| `HTTP GET /v1/runner/queue` | No — opaque count and version, no content | Runner token |
| `HTTP POST /v1/loop/snapshot` | Yes — leases and titles | PL-102b: memory title hidden |
| `HTTP POST /v1/owner/devices/{id}/revoke` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/owner/pair-codes` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/owner/questions/answer` | No record content — owner-entered answer | `n3_questions` (question flow) |
| `HTTP POST /v1/owner/tokens` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/owner/tokens/revoke` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/owner/tokens/rotate` | No — configuration, authentication, or static content | Inventory |
| `HTTP POST /v1/records` | No — creation acknowledgement | Inventory |
| `HTTP POST /v1/records/{id}/proposals` | No — proposal acknowledgement | Inventory |
| `HTTP PATCH /v1/records/{id}/links-tags` | No — links and tags acknowledgement | Inventory |
| `MCP add_fact` | No — session, lease, or acknowledgement | Inventory |
| `MCP answer_question` | No record content — coordinator-entered answer | `n3_questions` (question flow) |
| `MCP ask` | No — question IDs and state | Inventory |
| `MCP claim_next` | Yes — step and frozen canon | PL-102b: memory validation and task canon |
| `MCP heartbeat` | No — session, lease, or acknowledgement | Inventory |
| `MCP join` | No — session, lease, or acknowledgement | Inventory |
| `MCP landing_acquire` | No — landing lease, branch reference | Inventory |
| `MCP landing_record` | No — landing acknowledgement, IDs, and commit | Inventory |
| `MCP list_items` | Yes — records | PL-102b: states and roles |
| `MCP pass_up` | No — question IDs and state | Inventory |
| `MCP peek_work` | Yes — leases and titles | PL-102b: memory title hidden |
| `MCP propose_document` | No — proposal acknowledgement | Inventory |
| `MCP read_item` | Yes — records | PL-102b: states and roles |
| `MCP record_learning` | No — session, lease, or acknowledgement | Inventory |
| `MCP report_papercut` | No — session, lease, or acknowledgement | Inventory |
| `MCP request_approval` | No — approval IDs and state | Inventory |
| `MCP submit` | No — submission acknowledgement; internal fingerprint redacted from event reads | PL-102b: event and export |
| `MCP verify` | No — validation acknowledgement | PL-102b (`pl96_domains`) |
| `MCP wait_for_work` | No — counts and timeout | Inventory |
