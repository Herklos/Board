# 03. Storage through adapters, routing by kind, and the SQLite mirror

Status: planned. Rust agents only. This plan changes how new data is stored and re-scopes N6 (see the end).

## Requirement

Everything is stored through adapters, as before: SQLite now, then Anytype and GitHub, others later. The owner chose routing by kind of record. Engine state needs atomic transactions that GitHub and Anytype cannot give, so it stays on a transactional adapter.

## Today

- `hboard-core` defines the `Store` trait: records, runs, steps, verdicts, events, approvals, agents, sessions, schedules, holds, facts, landing and resource leases, and `transact`. Some methods have a default body that answers "not supported by this adapter" (resource leases); that is the pattern for optional capabilities.
- `hboard-sqlite` is the only adapter and the only crate that uses rusqlite. A conformance suite behind the `testing` feature must pass unchanged for any adapter.
- A `Record` is generic: `kind`, `status`, `fields_json`, `links_json`, `team`, `workflow`, `frozen_digest`, `hold_json`, `version`. New kinds therefore need no new table for their governance state.
- `hboard backup` (a consistent `VACUUM INTO` copy), `hboard restore` (refuses a live database, a newer schema or a corrupt file) and `hboard export` (NDJSON plus a manifest with hashes and counts) exist.

## Two layers

| Layer | Holds | Needs | Adapters |
| --- | --- | --- | --- |
| Engine store (`Store`) | Records and their governance state, runs, steps, verdicts, approvals, events, sessions, agents, holds, leases, schedules, facts. Also every pending (unapproved) revision | Atomic multi-write moves, idempotency keys, leases | SQLite. Any future adapter must pass the full conformance suite |
| Content store (`ContentStore`, new) | The body and structured fields of content kinds, as immutable revisions | Durable writes and reads by id. No transactions | SQLite (built in), Anytype, GitHub |

Content kinds are the ones of plans 04 and 05: phase, epic, release, milestone, vision, decision, persona, design, experience, and the other kinds proposed there. Task and spec row keep their body in the engine store, because their steps and verdicts commit in the same transaction as the record.

## Why a pointer and a digest

The record of a content kind lives in the engine store and carries `current_revision`, `current_digest`, `content_adapter` and its status. The text lives in the routed content adapter. A revision is immutable and identified by its SHA-256 digest over a canonical encoding of body and fields.

Write order is fixed, so a non-transactional adapter is safe:

1. Drafts and proposed revisions stay in the engine store. They belong to a run and change with it, atomically.
2. When the owner approves, the engine commits the approval and the new `current_revision` in one transaction, and enqueues a **publish** job in an outbox table in the same transaction.
3. The publisher writes the approved revision to the routed adapter, then marks the job done. It retries with back-off. The approval is not undone if the adapter is down.
4. Reads that matter for agents (canon, plan 05) come from the engine store's copy of approved revisions, never from the external adapter. So an adapter outage never changes what a builder is told.
5. Every read from an external adapter verifies the digest against the approved one.

Consequence: the engine store also keeps a copy of every approved revision. This is the **content mirror**: SQLite is the source for what was approved, and the external adapter is where it is published and where people may read or browse it.

## Drift: edits made outside HBoard

Anytype and GitHub can be edited by hand. HBoard cannot stop that, so it detects it.

- A periodic reconcile (and every read) compares the external object's digest with the approved digest.
- A mismatch marks the document `drifted`. A drifted document is not used as canon, the app shows "changed outside HBoard", and Needs you gets an item with two choices: adopt the outside text (it becomes a normal proposed revision and goes through the whole approval flow) or overwrite the outside copy from HBoard.
- Nothing outside ever becomes approved without the normal flow. That keeps the rule "approval changes content" true for every adapter.

## Routing

Proposed shape in `~/.hboard/daemon.yaml` (the exact keys are for the agent to propose and validate):

    projects:
      - name: default
        adapter: sqlite            # engine store
        db_path: ~/.hboard/default/board.db
        content:
          default: sqlite
          roadmap: anytype         # phase, epic, release, milestone, risk, idea
          product: anytype         # vision, decision, persona, design, experience
    adapters:
      anytype:
        type: anytype
        base_url: http://127.0.0.1:31009
        space: <space id>
        api_key_env: HBOARD_ANYTYPE_KEY
        api_version: "2025-11-08"

Validation rules, each with a code in `docs/CONFIG_ERRORS.md`: an unknown adapter name; a kind group routed to an adapter that lacks a required capability; an engine adapter that does not report transactions; a credential written in the file instead of an environment variable; a content group that names a kind that does not exist.

## Capabilities

Each content adapter reports what it can do, in the style of the existing default "not supported" methods:

| Capability | Meaning |
| --- | --- |
| `durable_write` | A successful write is durable |
| `markdown_body` | A document body can be stored as Markdown |
| `structured_fields` | Typed fields are kept and filterable |
| `typed_links` | Relations between documents are kept (blocks, depends on, cites) |
| `revision_history` | The adapter keeps old revisions itself (if not, the engine store's mirror is the history) |
| `external_edit_detection` | Cheap way to see that an object changed outside HBoard |
| `list_filter` | Server-side filtering by kind and field |

The app and `hboard doctor` show the capabilities of each adapter, and refuse to route a kind that needs one the adapter lacks.

## Adapters

**SQLite (built in).** Table for revisions and the publish outbox, added by a migration with a fixture upgrade test and the automatic pre-upgrade copy that already exists. Default for every content group, so a project without any `content:` section works exactly as the engine does today.

**Anytype (first external adapter).** What the public documentation shows, as read on 2026-12-02 and to be re-verified before building: a REST API served by the Anytype app (default `http://localhost:31009`, versioned by an `Anytype-Version` header, with API version 2025-11-08 current in its changelog), bearer authentication, and resources for spaces, objects, types, properties, lists and search. An object has a Markdown body, a type key and properties.

- One Anytype type per content kind, created if missing through the types API, with properties for `doc_id`, `revision_id`, `digest` and `status`.
- One object per document, holding the latest approved revision. Older revisions stay in the SQLite mirror; HBoard does not rely on Anytype's own history through the REST API, which the documentation read does not describe.
- Relations between documents use object links where the API supports them, otherwise properties holding document ids. This is a capability check, not an assumption.
- Open points to verify: whether the API works with no desktop app running (a headless host), the rate limits, how an object's last-edited time is exposed for drift detection, and how long an API key lives. Until these are checked the adapter is built behind an experimental flag.
- Dependency: a small HTTP client. The owner allows it if needed (open question 10). It needs a line in `docs/DEPENDENCIES.md`, and it is shared with the GitHub adapter. Anytype's MCP server is an alternative the owner mentioned; the open-questions file explains why the REST API is still preferred. Without it, a loopback-only client written over the standard library is possible for Anytype's local API.

**GitHub (later).** Two mappings: documents as Markdown files with front matter committed to a directory of the product repository, and release and milestone items mapped to GitHub Releases and Milestones. It reports `revision_history` (commits) and `external_edit_detection` (commit ids). It needs a token with repository scope, read from the environment. See the N6 re-scope below.

## The SQLite mirror for backup and restore

The owner asked for a mirror to back up and restore the SQLite data "if it makes sense". It does, in this form.

**What makes sense**

- A scheduled, consistent **snapshot** of each project's database (the same `VACUUM INTO` that `hboard backup` uses), plus an **NDJSON tail** since the last snapshot (the same format as `hboard export --since`), written to one or more backup targets. Snapshot plus tail gives point-in-time recovery between snapshots.
- A manifest for each set: project, schema version, binary version, last event id, file hashes and row counts.
- Retention (for example 7 daily and 4 weekly snapshots) applied by the mirror itself.
- Restore from a target with the guards `hboard restore` already has: refuse a live database, a newer schema, a corrupt file or a hash mismatch.
- A verification run that restores the newest set into a temporary directory and checks integrity, schema and counts against the manifest, so a backup that cannot be restored is noticed early.

**What does not make sense**

- Mirroring live engine state into Anytype or GitHub. They have no atomic restore, rate limits and API changes would silently break it, and the data includes evidence text and event payloads that do not belong in a notes app or a repository.
- Restoring engine state from the content adapters. They only hold approved content; the engine state (claims, leases, idempotency keys) cannot be rebuilt from them.

**Targets (first version, no new dependency)**

| Type | Meaning |
| --- | --- |
| `dir` | A local or mounted directory (a NAS, a synced folder, an external disk) |
| `command` | A command run by the daemon with the set's path in an environment variable, so any tool the owner trusts can ship it (rclone, restic, rsync, an S3 client). Encryption can happen there |

A native S3-compatible target (for example Hetzner object storage, in line with the owner's S3 and NDJSON preference) comes later with the shared HTTP client decision.

Proposed configuration:

    backup:
      targets:
        - name: nas
          type: dir
          path: /Volumes/nas/hboard
        - name: offsite
          type: command
          run: "rclone copy $HBOARD_BACKUP_DIR hetzner:hboard"
      schedule: "0 3 * * *"       # snapshot
      tail_every_minutes: 15      # NDJSON tail
      keep: { daily: 7, weekly: 4 }
      include: [projects]         # devices and tokens are opt-in

**Secrets.** Backups contain evidence text and event payloads. The device database and the token store hold hashes that restore access, so they are excluded unless the owner opts in, and then the target should be encrypted. The mirror never writes the UI secret. Encryption is left to the `command` target in the first version; a built-in option needs a dependency decision.

**Commands (proposed)**

    hboard mirror status
    hboard mirror run
    hboard mirror verify
    hboard restore --project default --from-mirror nas

`status` shows each target, its last success and failure, size and the age of the newest set. `doctor` warns when the newest set is older than twice the schedule. Settings shows the same (plan 01).

## What changes in N6

N6 (the GitHub adapter) says the adapter must pass the store conformance suite unchanged. A GitHub adapter cannot pass the transaction part, so as written it could never be an engine store. Re-scoped: GitHub is a content adapter (and later a mirror target for issue-shaped items) that passes a new content conformance suite. The owner agreed on 2026-12-02 (open question 9). The agent that lands PL-17 updates the N6 entry in the backlog.

## Acceptance

- A project with no `content:` section behaves exactly as today. The existing 600-plus tests pass unchanged.
- A content conformance suite exists in `hboard-core` behind the `testing` feature; the SQLite content store passes it, and a fake adapter that fails randomly proves the outbox: approve while the adapter is down, bring it back, the revision is published exactly once.
- Drift is detected: change an object outside HBoard, the document becomes `drifted`, canon excludes it, and adopting it creates a proposed revision that needs approval.
- A backup set restores into a clean directory and `hboard doctor` is clean on it. A set with a flipped byte is refused. Restore refuses to overwrite a database a daemon is using.
- No test depends on a fixed port, a fixed path or a running Anytype app. Adapter tests run against a recorded or fake server.
