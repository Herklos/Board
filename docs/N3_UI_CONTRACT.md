# N3 UI contract: questions in the inbox

Daemon side of questions. The inbox UI is `/app/`. This file is the JSON the UI reads and writes. It does not change `app/`.

Authentication is the UI secret cookie `hboard_ui` or a paired device cookie. A role token is `wrong_credential` (HTTP 403). No cookie is `no_ui_cookie` (HTTP 401). POST bodies are JSON only. A role token is never a substitute for the cookie.

`?project=` selects a hosted project the same way the other owner routes do.

## Needs-you

`GET /v1/needs-you` is the inbox object, not wrapped in `ok`. Keys, in order:

`approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`, `questions`, `stuck_sessions`.

`questions` is only questions in state `passed`, oldest `created_at` first, then `id`. That order is independent of the approval order (DN-37). An open question is absent.

Each item:

```json
{
  "id": "q-1",
  "kind": "question",
  "project": "default",
  "record_id": "default#1",
  "step_id": "step-1",
  "state": "passed",
  "question": "which file?",
  "asked_by_session": "sess-1",
  "asked_by_role": "builder",
  "pass_up_note": "The check needs a path.",
  "created_at": "2026-01-01T00:00:00Z",
  "step": { "id": "step-1", "name": "", "role": "builder", "flow_index": 0, "state": "leased" },
  "record": { "id": "default#1", "kind": "task", "status": "open", "title": "Fix the gate" }
}
```

`id` is the question id. It is not a record id. `kind` is the string `question`. There is no `answer` field. `step` is present when the step row exists, with `id`, `name`, `role`, `flow_index`, `state`. `record` is present when the record is in the same project, with `id`, `kind`, `status`, and `workflow` or `title` when those exist. `record.workflow` is omitted when the record has none.

When available, `asked_by_role` is the role recorded at ask time. Upgraded
databases backfill it from surviving sessions. A legacy question whose
session has already disappeared omits the field. `pass_up_note` is plain
text and appears only when a coordinator supplied a nonempty note. The byte
limit is 2048 before control-character cleaning and trimming.

## Record detail

`GET /v1/records/{id}` adds `questions` when the selected record has
questions. Rows use the existing `read_item` fields and include `open`,
`passed`, `answered` and `withdrawn`, ordered by creation time and id.

```json
{"questions":[{"id":"q-1","project":"default","record_id":"default#1","step_id":"step-1","asked_by_session":"sess-1","state":"open","question":"which file?","answer":null,"answered_by":null,"created_at":"2026-01-01T00:00:00Z","answered_at":null}]}
```

Role `read_item` omits open questions and questions belonging to other
roles. A legacy question with no captured role is visible only to its
original session once it leaves the open state. The inbox metadata is
excluded from role responses.

## List

`GET /v1/owner/questions` returns the same question objects, wrapped:

```json
{ "ok": true, "questions": [] }
```

The array is the same objects as `questions` on needs-you, oldest first. An empty inbox is `[]`.

## Answer

`POST /v1/owner/questions/answer` with `{"question_id","answer"}`.

Success is HTTP 200:

```json
{
  "ok": true,
  "question_id": "q-1",
  "step_id": "step-1",
  "record_id": "default#1",
  "state": "answered",
  "answer": "src/lib.rs",
  "answered_by": "person",
  "answered_at": "2026-01-01T00:01:00Z"
}
```

The person may answer a `passed` question only. The lease on the asking step stays. A second POST returns the first answer and does not replace it, including when the second body is over the size limit.

The same list is what `hboard questions list` prints. `hboard questions answer <id> --answer <text>` prints the id and the state, and does not print the answer.

```sh
hboard questions list
hboard questions answer <id> --answer <text>
```

## Errors

The body is `{"ok":false,"error":{"code","rule","next"}}`.

| code | HTTP | when |
| --- | --- | --- |
| `bad_answer` | 400 | `{}`, a body that is not a JSON object, or an empty answer on a question that is not already `answered` |
| `no_question` | 404 | unknown `question_id`, or a missing `question_id` when `answer` is non-empty |
| `wrong_state` | 409 | a non-empty answer for a question that is not `passed` and not `answered` |
| `too_large` | 413 | the answer is over 8192 bytes on a question that is still `passed` |
| `store` | 500 | the store failed |
| `wrong_credential` | 403 | a role token was sent |
| `no_ui_cookie` | 401 | no UI cookie and no device cookie |
| `foreign_origin` | 403 | POST Origin is not this daemon |

An answer that is only whitespace or control characters is empty after cleaning, so it is `bad_answer` unless that question is already `answered`. 8192 bytes is accepted. 8193 bytes on a still-`passed` question is `too_large`. An already-`answered` question returns HTTP 200 with the first answer before the size check.

## What the UI must not assume

- Needs-you and the owner list contain `passed` questions only. An open question appears in owner record detail only.
- Those items have no `answer` field. The answer is on this POST response, and in owner record detail, and on the asker's later `read_item` under `questions`.
- A second POST returns the first answer. The current app uses that HTTP 200 body to show the stored text and reload the inbox when another session answered first.
- `id` is the question id. Filing, approving, and holds use `record_id`.
- Questions sort by `created_at`, then `id`. Approvals keep their own order (DN-37).
