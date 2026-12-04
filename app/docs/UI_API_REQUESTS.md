# HBoard UI API requests

G1–G5 are on main. The examples describe the requested fields using fixtures for the `default` project.
Since W3-4b, the daemon sends the documented nested projections for G1 and G3.
Since W3-4a, G2 reads `created_at` from the approval row. The UI keeps the fallbacks below.
The additions preserve existing fields, project selection and authorization.
Each example isolates the named change so it can be tested independently.

## G1 · Approval record and step

`GET /v1/needs-you?project=default`

Before

```json
{"approvals":[{"id":"a12","step_id":"s42","summary":"Confirm the release checklist","summary_hash":"fixture-hash","state":"pending","decided_by":null,"decided_at":null,"note":null}],"needs_check":[],"holds":[],"waiting_spec_rows":[]}
```

After

```json
{"approvals":[{"id":"a12","step_id":"s42","summary":"Confirm the release checklist","summary_hash":"fixture-hash","state":"pending","decided_by":null,"decided_at":null,"note":null,"record":{"id":"r12","title":"Publish the release notes","kind":"task","workflow":"coding-task","status":"in_progress"},"step":{"id":"s42","name":"Human approval","role":"gate","flow_index":3,"state":"awaiting_approval"}}],"needs_check":[],"holds":[],"waiting_spec_rows":[]}
```

- The nested step matches `step_id`, and the record is the one linked to that step in the selected project.
- A missing association leaves its expansion absent and preserves the approval, its order and its decision hash.
- UI fallback uses the first line of `summary` and the original `step_id`.

## G2 · Approval creation time

`GET /v1/needs-you?project=default`

Before

```json
{"approvals":[{"id":"a12","step_id":"s42","summary":"Confirm the release checklist","summary_hash":"fixture-hash","state":"pending","decided_by":null,"decided_at":null,"note":null}],"needs_check":[],"holds":[],"waiting_spec_rows":[]}
```

After

```json
{"approvals":[{"id":"a12","step_id":"s42","summary":"Confirm the release checklist","summary_hash":"fixture-hash","state":"pending","decided_by":null,"decided_at":null,"note":null,"created_at":"2026-12-01T08:18:00Z"}],"needs_check":[],"holds":[],"waiting_spec_rows":[]}
```

- `created_at` is the recorded approval creation time in RFC 3339 UTC. It stays the same on subsequent reads.
- If the creation time is unavailable for an older row, omit the field. The UI omits the age.

## G3 · Record hold context

`GET /v1/needs-you?project=default`

Before

```json
{"approvals":[],"needs_check":[],"holds":[{"target":"default#r12","reason":"Waiting for release notes","who":"owner","since":"2026-12-01T08:30:00Z"},{"target":"team:core","reason":"Review staffing","who":"owner","since":"2026-12-01T08:35:00Z"}],"waiting_spec_rows":[]}
```

After

```json
{"approvals":[],"needs_check":[],"holds":[{"target":"default#r12","reason":"Waiting for release notes","who":"owner","since":"2026-12-01T08:30:00Z","record":{"id":"r12","title":"Publish the release notes","kind":"task","workflow":"coding-task","status":"on_hold"}},{"target":"team:core","reason":"Review staffing","who":"owner","since":"2026-12-01T08:35:00Z"}],"waiting_spec_rows":[]}
```

- A record hold expands only the record identified by the project and ID in `target`. Preserve the original target for hold actions.
- Team holds and unresolved targets omit `record`.
- UI fallback joins the target to a record from `GET /v1/board` in the same project.

## G4 · Record steps

`GET /v1/records/r12?project=default`

Before

```json
{"record":{"id":"r12","project":"default","kind":"task","status":"in_progress","fields_json":"{\"title\":\"Publish the release notes\"}","links_json":"{}","team":"core","workflow":"coding-task","run_id":"run12","frozen_digest":null,"hold_json":null,"version":1,"created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:18:00Z"},"verdicts":[]}
```

After

```json
{"record":{"id":"r12","project":"default","kind":"task","status":"in_progress","fields_json":"{\"title\":\"Publish the release notes\"}","links_json":"{}","team":"core","workflow":"coding-task","run_id":"run12","frozen_digest":null,"hold_json":null,"version":1,"created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:18:00Z"},"verdicts":[],"steps":[{"id":"s42","run_id":"run12","record_id":"r12","flow_index":3,"name":"Human approval","role":"gate","team":"core","state":"awaiting_approval","attempt":1,"max_attempts":1,"lease_owner":null,"lease_expires_at":null,"last_activity_at":"2026-12-01T08:18:00Z","next_run_at":null,"commit_sha":null,"payload_json":"{}"}]}
```

- Return the record's steps in the selected project in deterministic run and flow order. Return `steps: []` when none exist.
- Preserve the existing `record`, `verdicts` and missing-record response. The UI shows verdicts when `steps` is absent.

## G5 · Board and event pagination

`GET /v1/board?project=default` and `GET /v1/events?project=default&since=40`.
The pagination parameters are `limit` and `after`. The examples below show
the proposed `next_after` response field. Cursor strings are fixtures.

Before, board fixture with one record

```json
{"records":[{"id":"r12","project":"default","kind":"task","status":"in_progress","fields_json":"{\"title\":\"Publish the release notes\"}","links_json":"{}","team":"core","workflow":"coding-task","run_id":"run12","frozen_digest":null,"hold_json":null,"version":1,"created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:18:00Z"}]}
```

After, same fixture at `GET /v1/board?project=default&limit=1`

```json
{"records":[{"id":"r12","project":"default","kind":"task","status":"in_progress","fields_json":"{\"title\":\"Publish the release notes\"}","links_json":"{}","team":"core","workflow":"coding-task","run_id":"run12","frozen_digest":null,"hold_json":null,"version":1,"created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:18:00Z"}],"next_after":null}
```

Before, two events

```json
{"events":[{"seq":41,"at":"2026-12-01T08:18:00Z","project":"default","record_id":"r12","step_id":"s42","session_id":null,"kind":"approval.requested","idempotency_key":null,"result_json":"{}"},{"seq":42,"at":"2026-12-01T08:20:00Z","project":"default","record_id":"r12","step_id":"s42","session_id":null,"kind":"approval.decided","idempotency_key":null,"result_json":"{}"}]}
```

After, `GET /v1/events?project=default&since=40&limit=1`

```json
{"events":[{"seq":41,"at":"2026-12-01T08:18:00Z","project":"default","record_id":"r12","step_id":"s42","session_id":null,"kind":"approval.requested","idempotency_key":null,"result_json":"{}"}],"next_after":"events-41"}
```

- Omitting both pagination parameters preserves the current response shape and behavior, including the exclusive `since` filter.
- A paged response contains at most `limit` entries. It returns an opaque `next_after` when another page exists and `null` at the end.
- Passing `after=events-41` with the same project and `since=40` returns event 42 as the next entry. Event pages stay in ascending `seq` order.
- Board cursors use a stable order with a unique tie breaker. Paging an unchanged project returns each record once. Reject malformed or wrong-project cursors with 400.
- UI fallback shows 200 board records initially, reveals more on request and polls events with `since` only.

## PL-03 · Daemon settings

`GET /v1/settings`

```json
{"editable":false,"listen":"127.0.0.1:7878","public_url":null,"listen_all_interfaces":false,"data_dir":"/home/owner/.hboard","daemon_config":"/home/owner/.hboard/daemon.yaml","projects":[{"name":"default","engine_adapter":"sqlite","content_adapters":["sqlite"],"config_dir":null,"db_path":"/home/owner/.hboard/board.db"}],"versions":{"binary_version":"0.1.0","commit":"fixture","schema_version":7}}
```

Project paths resolve to null when outside the daemon data directory or unavailable.

## PL-03 · Daemon about

`GET /v1/about`

```json
{"versions":{"binary_version":"0.1.0","commit":"fixture","schema_version":7},"started_at":1780000000,"app_source":"placeholder"}
```

## PL-02 · Agents directory

`GET /v1/agents?project=default`

```json
{"project":"default","quiet_after_secs":1200,"roles":[{"name":"builder","title":"Builder","description":"Implements approved work.","tools":["read","write"],"reads":["task"],"writes":["task"],"independent_of":null,"teams":["implementation"],"live_session_count":1,"health":{"missing_description":false,"no_live_session":false}}],"identities":[{"id":"builder-workstation","live_session_count":1,"machines":[{"name":"workstation","created_at":"1780000000","last_seen_at":"2026-05-28T20:30:00Z","revoked_at":null}],"projects":[{"project":"default","role":"builder","unknown_role":false,"sessions":[{"id":"session-1","harness":"codex","model":"gpt","model_family":"openai","machine":"workstation","started_at":"2026-05-28T20:00:00Z","last_seen_at":"2026-05-28T20:30:00Z","health":"active"}]}]}]}
```

Project selection follows Board. Session health is `active`, `quiet`, or `at_risk`. Render role metadata and session declarations as plain text.

## PL-12 · Content routing on settings

`GET /v1/settings` keeps every existing field. Each project object includes `content_routing` in addition to `engine_adapter` and `content_adapters`. A project with no `content:` section is one row: group `default`, adapter `sqlite`.

```json
{"group":"default","adapter":"sqlite","capabilities":["durable_write","markdown_body","typed_links","revision_history"]}
```

`content_adapters` is the sorted names of those adapters. SQLite does not report `external_edit_detection`.

## PL-13 · Drift on the record and on Needs you

`GET /v1/records/{id}` adds `drifted` (boolean) beside `record`, `verdicts`, and `steps`. The handler reconciles that document first. Existing fields stay.

`GET /v1/needs-you` adds `drift` after `waiting_spec_rows`. Each item is `doc_id`, `external_digest`, `detected_at`, and `choices` of `adopt` and `overwrite`. An empty list is `[]`. A later questions array, if one is added, appends after `drift`.

`POST /v1/documents/{id}/drift` with `{"choice":"adopt"}` or `{"choice":"overwrite"}`. Same cookie and origin checks as the other owner posts. `200` and `{"ok":true,"doc_id","choice"}` on success. `400` `bad_choice` when `choice` is missing or anything else. `404` `not_found` when no open item exists. `409` when the store returns `drift_already_chosen` or `nested_transaction`. `500` `store` for other store errors. Adopt and overwrite do not change approved content. The UI for the two choices is a later order.

## PL-15 · Backup block

`GET /v1/settings` adds a read-only `backup` object. The historical settings example above stays as it was. This block is additive.

```json
{"targets":[{"name":"disk","type":"dir","last_success":null,"last_failure":null}],"newest_set_age_seconds":null,"newest_set_bytes":null}
```

`type` is `dir` or `command`. Times are Unix seconds, or null when that target has not succeeded or failed. The browser does not receive a path, a command argv, or the last error string. Show the target name and type only.

## PL-25 · Roadmap and releases

Owner credential only, same as `GET /v1/board`. `Cache-Control: no-store` is the existing middleware. Pagination is `limit` and `after`. Without those parameters the body omits `next_after`. A cursor is `roadmap:<hex project>:<id>` or `releases:<hex project>:<id>`. A malformed or wrong-project cursor is 400. A missing release is 404.

Before, these paths were not registered.

After, `GET /v1/roadmap?project=default`:

```json
{"now":[{"id":"phase-now","goal":"Ship the notes","horizon":"now","order":0,"epics":[{"id":"epic-1","goal":"Publish the notes","status":"open","done":false,"progress":{"done":0,"total":1},"blockers":[{"id":"epic-2","kind":"epic"}]}]}],"next":[],"later":[]}
```

After, the same project at `GET /v1/roadmap?project=default&limit=1` when another phase remains:

```json
{"now":[{"id":"phase-now","goal":"Ship the notes","horizon":"now","order":0,"epics":[{"id":"epic-1","goal":"Publish the notes","status":"open","done":false,"progress":{"done":0,"total":1},"blockers":[]}]}],"next":[],"later":[],"next_after":"roadmap:64656661756c74:phase-now"}
```

`64656661756c74` is the hex of `default`. Phases are grouped by `horizon` (`now`, `next`, otherwise `later`). An epic is under a phase when it has a typed `part_of` to that phase, or `fields.phase` names the phase id. `progress` counts tasks with a typed `part_of` to the epic. `done` is true only when that evaluation says the epic is done. `blockers` are `depends_on` targets that are not accepted. When pagination is omitted, epics with no phase are an extra `later` phase whose `id` is null.

After, `GET /v1/releases?project=default`:

```json
{"releases":[{"id":"rel-1","version":"2.0.0","state":"planned","target_date":"2026-12-31","notes_ref":"","checklist":{"done":0,"total":0},"content":{"tasks":[{"id":"task-1","status":"done"}],"epics":[{"id":"epic-1","status":"approved"}]}}]}
```

After, `GET /v1/releases/rel-1?project=default`:

```json
{"release":{"id":"rel-1","version":"2.0.0","state":"planned","target_date":"2026-12-31","notes_ref":"","checklist":{"done":0,"total":0},"content":{"tasks":[{"id":"task-1","status":"done"}],"epics":[{"id":"epic-1","status":"approved"}]}}}
```

`content.tasks` are records with a typed `ships_in` to the release. `content.epics` are records with a typed `targets` to the release. `state` is the record status when that status is `frozen` or `released`, and `fields.state` otherwise. `notes_ref` is the notes draft reference. Checklist progress counts `{done: true}` entries in `fields.checklist`. When that array is absent and `checklist_ref` names a record, the progress is 1/1 if that record is `done` or `approved`, and 0/1 otherwise. With neither, it is 0/0. A paged release list adds `next_after` the same way the roadmap does.

## PL-30 · Product documents

Owner cookie only. A role-token bearer on these routes is 403 `wrong_credential`. No cookie is 401 `no_ui_cookie`. Record ids contain `#` and must be percent-encoded in the path. `project` selects the daemon project, as on the other owner routes.

`GET /v1/documents?project=default&kind=design`

An unknown or empty `kind` returns an empty `documents` array when the name is not a product kind. Omit `kind` to list vision, decision, persona, design, and experience. The response is the engine JSON, not wrapped in `ok`.

```json
{"documents":[{"id":"default#1","kind":"design","status":"current","revision_id":"rev-1","digest":"sha256:abc","title":"Source Sans 3"}]}
```

`title` is the first non-empty of `fields.title`, `fields.name`, and `fields.statement`. `status` is `current`, `pending`, `drifted`, or `superseded`. `pending` means there is no approved pointer yet, or a run is `running` or `held`. `drifted` means the published digest differs from the current pointer.

`GET /v1/documents/default%231?project=default`

While a later edit is pending, this still returns the approved body and fields, with `status` `pending`.

```json
{"id":"default#1","kind":"design","status":"pending","body":"Approved body.","fields":{"tokens":{}},"revision_id":"rev-1","digest":"sha256:abc"}
```

`GET /v1/documents/default%231/revisions?project=default`

Approved revisions, oldest first. `diff` is a line diff against the previous revision. The first revision has an empty diff.

```json
{"revisions":[{"revision_id":"rev-1","digest":"sha256:abc","created_at":"2026-12-02T00:00:00Z","author":"owner","diff":""}]}
```

`POST /v1/documents?project=default`

Files an owner draft and leaves it for the critic. Send `Idempotency-Key`. The body is `{kind, body, fields}` and an optional `record_id` when editing an existing document. Success is wrapped. A pending edit does not replace the approved body.

```json
{"kind":"vision","body":"People can see the work.","fields":{"statement":"A board people trust.","principles":["plain"],"non_goals":["canon"]}}
```

```json
{"ok":true,"result":{"record_id":"default#1","workflow":"product-change","run_id":"run-1","step_id":"step-1","kind":"vision"}}
```

Refusal:

```json
{"ok":false,"error":{"code":"schema_invalid","rule":"vision needs a statement.","next":"Add the missing field."}}
```

`schema_invalid`, `bad_fields`, `tokens_invalid`, `contrast_failed`, `orphan_token`, `kind_not_writable`, and `reference_missing` are 400. `decision_immutable` and `document_busy` are 409. `not_found` and `not_product_kind` are 404. `too_large` is 413. A store failure is 500. An accepted decision is not edited in place: file a new decision whose `supersedes` names it.

## UI-10 · Effective timing

`GET /v1/settings`

Before: the response has no timing or approval-limit fields. The Settings Timing page says the values are not available.

After, add the effective values and where each one came from:

```json
{"timing":{"inactivity_secs":{"value":2400,"source":"default"},"lease_build_secs":{"value":900,"source":"file"},"lease_review_secs":{"value":900,"source":"default"},"approval_ttl_secs":{"value":604800,"source":"default"}}}
```

- `source` is `default` or `file` for each value. Do not invent a third source.
- The UI shows these numbers only after the daemon returns them. Until then the Timing page stays the unavailable line.

## UI-10 · This device

`GET /v1/owner/devices`

Before: each device is `{id, label, created_at, last_seen_at, revoked_at}` and none is marked as the browser that asked.

After, mark the device that owns the current UI cookie:

```json
{"ok":true,"result":[{"id":"dev_current","label":"This browser","created_at":"2026-05-28T20:00:00Z","last_seen_at":"2026-05-28T20:30:00Z","revoked_at":null,"current":true}]}
```

- At most one row has `current: true`. A missing flag means the UI does not guess.
- The Account page shows that sentence until the flag exists.

## UI-10 · Sign out other devices

`POST /v1/owner/devices/revoke-others`

Before: signing out every other device is one `POST /v1/owner/devices/:id/revoke` per id. The browser must not do that.

After:

```json
{"ok":true,"result":{"revoked":["dev_other"]}}
```

- Revoke every device except the one that owns the current UI cookie.
- Return the revoked ids. Do not return tokens, hashes, or the UI secret.
- The Account page omits "Sign out all other devices" until this route exists.

## UI-11 · Pending design tokens

Answered by WO-27: `GET /v1/documents/{id}` carries `proposed` while the document is pending or drifted and a gate for it is open (DN-106).

`GET /v1/documents/{id}` returns the approved body and fields while a later edit is pending. `GET /v1/documents/{id}/revisions` returns approved revisions only. `hboard tokens export` reads the approved mirror only. None of those responses carries the proposed token object.

Before: a pending design document has `status` `pending` and `fields.tokens` from the approved revision. The theme page can preview that approved set. It cannot show the proposed set beside it.

After, when `status` is `pending` or `drifted`, add the unapproved token object:

```json
{"id":"default#1","kind":"design","status":"pending","body":"Approved body.","fields":{"tokens":{"color":{"light":{"background":"#ffffff"}}}},"revision_id":"rev-1","digest":"sha256:abc","proposed":{"body":"Proposed body.","fields":{"tokens":{"color":{"light":{"background":"#f5f6f4"}}}},"revision_id":null}}
```

- `proposed` is absent when there is no unapproved edit.
- `proposed.fields.tokens` is the token object the owner or the designer filed, including a revision the daemon has not approved.
- The preview stays on the client. It does not call `tokens export` or an external design tool.
- The theme page shows the approved preview only until this field exists.

## UI-11 · Planning proposal diffs in Needs you

Answered by WO-27: planning approvals in `GET /v1/needs-you` carry `pm_diff`, bounded to 4096 bytes with an explicit marker (DN-106).

`GET /v1/needs-you?project=default` returns the pending gate, record, summary and
summary hash. The gate summary carries reviewer evidence. It does not carry the
staged revision or its diff. The generic record read exposes working fields and
the document history route is restricted to product kinds. Neither identifies
the before and after revisions bound to a planning gate.

Add a `pm_diff` field to the existing approval projection when the gate is for
a planning proposal. Capture the proposed revision when the gate opens so the
diff represents the change the owner is being asked to approve. For example,
an excerpt of a pending approval:

```json
{"id":"a12","record":{"id":"default#1","kind":"milestone","status":"open"},"pm_diff":"- 2026-12-10\n+ 2026-12-14"}
```

- Diff the approved fields and links against the proposed revision for this
  exact approval. For a new item, diff against empty content.
- Return the diff as plain text and omit the field for other approvals.
  Preserve the summary, the existing owner credential and project checks.

## UI-11 · Initial release proposal workflow

Answered by WO-27: `examples/hboard/workflows/release-initial.yaml` is written by `hboard init` and enters review in `planned` state (DN-106).

`POST /v1/records` accepts a release proposal with an explicit project workflow.
The example project's `release-prepare` requires inbound links from finished
work before accepting an owner proposal. A new release has no ID for those
inbound links until the request succeeds. The example's `release-run` starts the
checklist workflow and its final gate marks the release as released.

Provide an example workflow for an initial owner release proposal that enters
review in `planned` state. Keep the existing guard on `release-prepare` so owners
can link accepted work before proposing a freeze. The UI passes the owner's
workflow name through and displays a refusal from the daemon.

## PL-32 canon preview

`GET /v1/canon/preview?project=default&task=default%23rec-1` takes a task or epic id. Encode the `#` in record ids. Send the owner cookie or paired-device credential, or a builder bearer token scoped to the project. Builder callers can also select the project with `X-HBoard-Project`.

```json
{
  "record_id": "default#rec-1",
  "frozen": false,
  "canon": {
    "budget_tokens": 4000,
    "used_tokens": 3,
    "extracts": [{
      "doc_id": "default#vision-1",
      "kind": "vision",
      "revision_id": "rev-1",
      "revision_digest": "e6c114c2b4c9bac72b366b58ecb5759178bb99b1a2ccda606143473bb0ff8b17",
      "section": "principles",
      "digest": "d32dd450136d73bbf72ad90fb3ec61cbbd5f8c09245053bb0fcc59a3b17fda8c",
      "priority": "always_on",
      "tokens": 3,
      "text": "[\"Plain\"]"
    }],
    "dropped": [],
    "drifted": []
  }
}
```

A claimed task returns `frozen: true` and its saved selection. An epic or unclaimed task returns the live selection. Each dropped entry has the same metadata as an extract, with `reason: "budget"` in place of `text`. `drifted` contains document ids. Priority is `linked`, `always_on`, `persona`, or `decision`. Missing or unsupported items return `task_required` or `not_canon_item` (400) or `not_found` (404). Auth refusals use the owner route error envelope.

When filing a task with `POST /v1/records`, optional `fields.personas` and `fields.tags` arrays provide canon references. Optional `links` takes typed `informs` or `part_of` links to product documents and `part_of` links to approved epics. Epic files already accept fields and typed links.

## N3 · Questions (UI-14)

The Needs you Questions section and the answer form use `docs/N3_UI_CONTRACT.md`. The gaps below are fields the UI needs and the daemon does not send at `origin/main` 880c20f. The UI handles each one without the field, as noted.

### N3-1 · Record detail questions

`GET /v1/records/{id}?project=default`

The owner record response has `record`, `verdicts`, `steps` and `drifted`, and no questions. The record screen cannot show a step's question, its state or its answer, so it shows none.

Wanted: a `questions` array on the same response, one object per question on this record, with the fields `read_item` already sends:

```json
{"questions":[{"id":"q-1","record_id":"default#1","step_id":"step-1","asked_by_session":"sess-1","state":"answered","question":"which file?","answer":"src/lib.rs","answered_by":"person","created_at":"2026-01-01T00:00:00Z","answered_at":"2026-01-01T00:01:00Z"}]}
```

- Every state (`open`, `passed`, `answered`, `withdrawn`) is returned, so the record screen can show answered and withdrawn questions read only. Open questions stay visible to the owner here only.
- The field is omitted when the record has no questions, or present as `[]`.
- UI fallback: the record screen reads `questions` when present and shows nothing when absent. It projects `id`, `step_id`, `state`, `question` and `answer` (`app/ui/questions.ts`, `presentRecordQuestions`).

**WO-33 · a62ef87.** Owner record detail now includes all four question states and omits the array when the record has none.

### N3-2 · Pass-up note

`POST /v1/call/pass_up` takes `note` (at most 2 KiB) and `pass_up_inner` checks its length but does not store it. The needs-you item and `GET /v1/owner/questions` cannot show it.

Wanted: a `pass_up_note` string on each passed question item in needs-you and the owner list, omitted when the coordinator gave no note:

```json
{"id":"q-1","state":"passed","pass_up_note":"The builder needs the file path before it can continue.", "...": "..."}
```

- UI fallback: no note is shown. The question text is shown alone.

**WO-33 · a62ef87.** Both owner inbox endpoints expose the cleaned `pass_up_note` when it is nonempty.

### N3-3 · Role of the asker

`asked_by_session` is the session id only. The inbox has no role to show, so the Questions card reads "Asked by sess-1".

Wanted: `asked_by_role` on each question item in needs-you and the owner list, the role of the asking session (`"builder"`).

- UI fallback: the session id only.

**WO-33 · a62ef87.** Both owner inbox endpoints expose the role captured at ask time. A legacy question omits the field if its original session was already missing at upgrade.

### N3-4 · Answer that was answered elsewhere

`POST /v1/owner/questions/answer` on a question that is already `answered` returns HTTP 200 with the first stored answer, and no error. The UI cannot tell from the status code that the person's text was not stored.

The UI compares the returned `answer` with the text sent. When they differ it shows "This question was already answered", shows the stored answer, and reloads the list. That comparison uses the UI's cleaning, so a text that differs only in characters the daemon strips can show this message when the person's answer was in fact stored.

Wanted, if the owner wants a refusal instead: HTTP 409 with code `already_answered`, `rule` set to the stored answer, when the sent `answer` differs from the stored one. Same-text replays stay HTTP 200.

**WO-33 · a62ef87.** The HTTP 200 replay stays. The merged UI uses that success body to display the stored answer and reload. Its generic 409 branch would skip both.

### Not requested

- No `Idempotency-Key` is needed. The daemon makes the answer idempotent by question state.
- No question hash. The contract binds an answer by `question_id` only; the question text does not change after it is passed.

## WO-28 timing settings for UI-16

The daemon returns the saved `value`, its `source`, the `running_value`
and a per-key `restart_required` flag. Save explicitly with
`PATCH /v1/settings` and an idempotency key. A null value resets a key to
the file or default baseline. Read settings after saving or resetting.
The [settings UI contract](../../docs/SETTINGS_UI_CONTRACT.md) lists the
six editable keys, ranges, and refusal codes.

## UI-16 · What the Timing page still cannot show

Both gaps are answered in the UI without the daemon field. Neither blocks the page.

1. **Recent changes.** The design's Recent changes card lists who changed which key, when, and the old and new
   values. WO-28 writes that audit row for every changed override but `GET /v1/settings` does not return it.
   Wanted: a `timing_changes` array on the same response, newest first and bounded, each row with `key`, `old`,
   `new`, `at` and `actor` (`local-ui` or `device:<id>`), and no credentials, paths or URLs. UI fallback: the card
   lists only the changes saved from the open page and says the daemon keeps the full audit.
2. **Refusal text.** `PATCH /v1/settings` refuses with `error.code` and `error.key` and no `rule` or `next`.
   The app words each code itself (`setting_range`, `setting_type`, `setting_not_editable`,
   `invalid_settings_object`, `bad_idempotency_key`, `idempotency_conflict`). If the daemon later sends `rule`
   and `next`, the app shows those for any code it has no wording for.
