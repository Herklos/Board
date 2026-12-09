# Links and tags API

Owner routes use the same credential and peer rules as the [domain API](DOMAINS_API_CONTRACT.md).
`project=<name>` selects a hosted project. The stored `links_json` array is unchanged:
a typed link is still `{"type","target"}`, and `blocks` is still not stored.

## `related_to`

The vocabulary is `part_of`, `depends_on`, `targets`, `ships_in`, `informs`,
and `related_to`. `related_to` may connect any planning kind with any planning
kind or product document. It is stored on the record that files it. Reading
either record returns a `links` array. Each item has `type`, `target`,
`direction` (`out` or `in`), `title`, and `status`. An incoming `depends_on`
is returned as `type` `blocks` and `direction` `in`. An incoming `related_to`
is `direction` `in`. `title` and `status` describe the other record.

A `related_to` to the same id is `link_self`. The same target twice is
`duplicate_link`. A missing id is `link_target_missing`. There is no cycle
check and no date check.

## Dependencies that block a claim

A task with one or more `depends_on` links is not claimable while any target
is missing or unsettled. A task is settled when it is accepted (status `done`
or `approved`, and one step `accepted`). Every other kind is settled at
`approved` or `done`. `claim_next` and `peek_work` skip the task. When nothing
else is claimable, `claim_next` returns:

```json
{ "step_id": null, "reason": "blocked_by:dependency", "next": "Wait for <id>." }
```

`peek_work` then has `claimable` 0 and the same `next`. A record with no
`depends_on` link is not affected. The task becomes claimable again when the
target is settled or the link is removed. Writing a cycle returns
`dependency_cycle` and leaves the previous links in place.

`GET /v1/board` adds three fields on each record and does not remove any
existing field:

| Field | Meaning |
| --- | --- |
| `blocked_by` | Ids of unsettled `depends_on` targets, including a missing id |
| `blocks_count` | How many records `depends_on` this one |
| `related_count` | Distinct `related_to` records, either direction |

`GET /v1/records/{id}` puts the same fields and the `links` array on `record`.

A reverse write for an existing `related_to` relation returns
`duplicate_link`. The original relation is visible from both records.
The check runs when the link is proposed and again when that proposal is
approved. It sees published links and pending proposals on both records.
A pending edit that drops a published link does not make the reverse
publishable. The relation is stored once.

## Creating records inside `links`

`POST /v1/records` accepts the existing `{"type","target"}` link and, for
`depends_on` and `related_to` only:

```json
{"type": "depends_on", "new": {"title": "Follow-up", "kind": "task", "criterion": "[test] done"}}
```

`kind` defaults to the parent's kind. `criterion` defaults to `title`. The new
records are created in the same transaction as the parent, with the parent's
domains and team, and the same field checks as a normal create of that kind.
A malformed element rejects the entire request and reports its zero-based index
as `links[index]`. The resulting `depends_on` graph is checked for a cycle. More than 10 new records or more than 30 links returns `too_large`
and writes nothing. The result includes `created`, the new ids in link order.
The same `Idempotency-Key` and request return that result again. Reusing the
key with different content, or with the other create shape (a single record
versus `links[].new`), returns `idempotency_conflict`. A result stored by an
older version, with no request fingerprint, still replays. Grouped creation
reserves the `grouped:` key prefix for internal calls.

An owner may send fields and links when filing a `spec_row`, including
`related_to` and `depends_on` links to existing or newly filed records.
Product document proposals accept `fields.links` containing typed
`related_to` or `overrides` links to existing records.

## Tags

`fields.tags` is an array of strings on every kind. On write the daemon trims,
lowercases, drops duplicates, and sorts. A label is 1 to 32 characters from
`a-z`, `0-9`, `-`, `_`, `/`, and `:`. A record holds at most 12. A bad label
is HTTP 409 `invalid_tag`, and `error.key` is the label that failed. Product documents use the same normalized labels for canon selection.

Only the owner may create, change, or remove tags. A role request that supplies
a tag field returns HTTP 403 `tags_owner_only` on creation, linked creation,
document proposals, submit evidence, and workflow filing. Approval of a
role-authored product revision copies the previous approved revision’s tags.

SQLite migration 22 adds `record_tags(project, record_id, tag)` and the
index on `(project, tag)`. Migration 23 rebuilds the index safely from
historical arrays and removes the old triggers. Record writes use the same
Rust normalization as the rebuild. The index includes only nonempty strings
from arrays. Export NDJSON carries the labels inside `fields_json`.

Board and roadmap cursors carry the project, domain, and tag of the original
request. Using a cursor with different filters returns `invalid_cursor`.
Start a fresh page to replace a cursor issued before filter binding.

One `tag=<name>` parameter filters `GET /v1/board`, `GET /v1/roadmap`,
`GET /v1/needs-you`, `GET /v1/needs-you/all`, and `GET /v1/documents`. It
combines with `domain` by intersection. A repeated `tag` or a comma is HTTP
400 `invalid_tag_filter`. An unknown label returns the usual empty arrays,
not 404. A cursor is valid only for the same route, project, domain, and tag.

`GET /v1/tags?project=<name>[&domain=<name>]` returns:

```json
{ "tags": [{ "name": "alpha", "count": 3 }] }
```

The list is ordered by `count` descending, then `name` ascending, and stops
at 200. `domain` uses the same single-name rule as the other filtered reads.
A memory record contributes only the tags and link label from its approved
revision.

## Replacing links and tags

`PATCH /v1/records/{id}/links-tags` is owner-only, with the same credential
gate as `POST /v1/records`. The body is `{ "tags": [...], "links": [...] }`.
Each field is optional; sending one replaces that field and leaves the other
unchanged. `links` uses the same element shape as creation, including `new`
records, and the same checks: `dependency_cycle`, `duplicate_link`,
`link_self`, `invalid_tag`, `too_large`, and `links[index]`. A cycle names
the record that closes it in `error.key` and in the rule text. The request
requires `Idempotency-Key`. The same key and body return the stored result.
A different body with that key returns `idempotency_conflict`.

DN-L11: filing already accepted links and tags, and no later owner route
could change them. This patch is the replacement write, not a second shape.
