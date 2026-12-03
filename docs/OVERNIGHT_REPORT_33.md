# WO-26 — Needs you across projects

Implementation commit `e585174`. The aggregate uses the same serialized
project projection as the existing inbox. It keeps configured project
order, item order and WO-27 planning diffs. The existing per-project
writer and its byte order are preserved by the same golden tests.
The aggregate adds project names to needs-check steps, holds and drift.
It has no write route. The decision test takes an approval from the
aggregate, checks refusal in another hosted project, approves in the
correct one and reads the fresh total.

A corrupt inherited-project database exercised the existing daemon
startup path that can skip an unreadable source. The aggregate returned
a `store_error` slot between the two healthy slots in configured order.
Startup rules remain unchanged. At request time, a failed main inbox
read yields the same error slot. A failed stuck-session read preserves
its contract's `null` marker. The five-project test covers 300 items
each in five sections under a three-second bound. The credential canary
and role bearer refusal tests also passed.

## paste into app/docs/UI_API_REQUESTS.md

WO-26 adds owner-only `GET /v1/needs-you/all`. See
[the aggregate contract](../../docs/NEEDS_YOU_ALL_UI_CONTRACT.md) for
project slots, partial failures, totals, polling and decision routing.

## Real daemon output

Real port-zero daemon, three SQLite project stores and one item per
section per project. The probe compared the response with each separate
project inbox.

```json
{
  "projects": [
    {
      "approvals": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "decided_at": null,
          "decided_by": null,
          "id": "zeta-approval-0",
          "note": null,
          "pm_diff": "+ body: Proposed\n+ title: \"Plan a change\"\n+ links: []",
          "project": "zeta",
          "record": {
            "id": "zeta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "state": "pending",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0",
          "summary": "Review this item",
          "summary_hash": "decision-fingerprint"
        }
      ],
      "drift": [
        {
          "choices": [
            "adopt",
            "overwrite"
          ],
          "detected_at": "1796334747",
          "doc_id": "zeta#policy",
          "external_digest": "f447e38b02f6f79c2513b053fb205d944e3efff42808d3b319a14341b26025b0",
          "project": "zeta"
        }
      ],
      "holds": [
        {
          "project": "zeta",
          "reason": "Owner review",
          "record": {
            "id": "zeta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "since": "2026-12-03T21:52:27Z",
          "target": "zeta#item-0",
          "who": "engine"
        }
      ],
      "needs_check": [
        {
          "attempt": 0,
          "commit_sha": null,
          "flow_index": 0,
          "id": "check-0",
          "last_activity_at": null,
          "lease_expires_at": null,
          "lease_owner": null,
          "max_attempts": 3,
          "name": "builder.implement",
          "next_run_at": null,
          "payload_json": null,
          "project": "zeta",
          "record_id": "zeta#item-0",
          "role": "builder",
          "run_id": "fixture",
          "state": "needs_check",
          "team": "implementation"
        }
      ],
      "project": "zeta",
      "questions": [
        {
          "asked_by_role": "builder",
          "asked_by_session": "fixture-session",
          "created_at": "2026-12-03T21:52:27Z",
          "id": "q-0",
          "kind": "question",
          "pass_up_note": "Owner input requested",
          "project": "zeta",
          "question": "Which test?",
          "record": {
            "id": "zeta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "record_id": "zeta#item-0",
          "state": "passed",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0"
        }
      ],
      "stuck_sessions": [
        {
          "continues": 3,
          "evidence": "3 continues without progress; no leased step; last call at 2026-12-03T21:52:27Z.",
          "harness": "fixture-harness",
          "id": "fixture-session",
          "identity": "fixture-agent",
          "kind": "stuck_session",
          "last_call_at": "2026-12-03T21:52:27Z",
          "machine": "fixture-machine",
          "project": "zeta",
          "reason": "no_progress",
          "record_id": null,
          "role": "builder",
          "session_id": "fixture-session",
          "step_id": null,
          "stopped_at": "2026-12-03T21:52:27Z"
        }
      ],
      "waiting_spec_rows": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "fields_json": "{\"title\":\"spec-0\"}",
          "frozen_digest": null,
          "hold_json": null,
          "id": "zeta#spec-0",
          "kind": "spec_row",
          "links_json": "[]",
          "project": "zeta",
          "run_id": null,
          "status": "open",
          "team": null,
          "updated_at": "2026-12-03T21:52:27Z",
          "version": 1,
          "workflow": null
        }
      ]
    },
    {
      "approvals": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "decided_at": null,
          "decided_by": null,
          "id": "alpha-approval-0",
          "note": null,
          "pm_diff": "+ body: Proposed\n+ title: \"Plan a change\"\n+ links: []",
          "project": "alpha",
          "record": {
            "id": "alpha#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "state": "pending",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0",
          "summary": "Review this item",
          "summary_hash": "decision-fingerprint"
        }
      ],
      "drift": [
        {
          "choices": [
            "adopt",
            "overwrite"
          ],
          "detected_at": "1796334747",
          "doc_id": "alpha#policy",
          "external_digest": "f447e38b02f6f79c2513b053fb205d944e3efff42808d3b319a14341b26025b0",
          "project": "alpha"
        }
      ],
      "holds": [
        {
          "project": "alpha",
          "reason": "Owner review",
          "record": {
            "id": "alpha#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "since": "2026-12-03T21:52:27Z",
          "target": "alpha#item-0",
          "who": "engine"
        }
      ],
      "needs_check": [
        {
          "attempt": 0,
          "commit_sha": null,
          "flow_index": 0,
          "id": "check-0",
          "last_activity_at": null,
          "lease_expires_at": null,
          "lease_owner": null,
          "max_attempts": 3,
          "name": "builder.implement",
          "next_run_at": null,
          "payload_json": null,
          "project": "alpha",
          "record_id": "alpha#item-0",
          "role": "builder",
          "run_id": "fixture",
          "state": "needs_check",
          "team": "implementation"
        }
      ],
      "project": "alpha",
      "questions": [
        {
          "asked_by_role": "builder",
          "asked_by_session": "fixture-session",
          "created_at": "2026-12-03T21:52:27Z",
          "id": "q-0",
          "kind": "question",
          "pass_up_note": "Owner input requested",
          "project": "alpha",
          "question": "Which test?",
          "record": {
            "id": "alpha#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "record_id": "alpha#item-0",
          "state": "passed",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0"
        }
      ],
      "stuck_sessions": [
        {
          "continues": 3,
          "evidence": "3 continues without progress; no leased step; last call at 2026-12-03T21:52:27Z.",
          "harness": "fixture-harness",
          "id": "fixture-session",
          "identity": "fixture-agent",
          "kind": "stuck_session",
          "last_call_at": "2026-12-03T21:52:27Z",
          "machine": "fixture-machine",
          "project": "alpha",
          "reason": "no_progress",
          "record_id": null,
          "role": "builder",
          "session_id": "fixture-session",
          "step_id": null,
          "stopped_at": "2026-12-03T21:52:27Z"
        }
      ],
      "waiting_spec_rows": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "fields_json": "{\"title\":\"spec-0\"}",
          "frozen_digest": null,
          "hold_json": null,
          "id": "alpha#spec-0",
          "kind": "spec_row",
          "links_json": "[]",
          "project": "alpha",
          "run_id": null,
          "status": "open",
          "team": null,
          "updated_at": "2026-12-03T21:52:27Z",
          "version": 1,
          "workflow": null
        }
      ]
    },
    {
      "approvals": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "decided_at": null,
          "decided_by": null,
          "id": "beta-approval-0",
          "note": null,
          "pm_diff": "+ body: Proposed\n+ title: \"Plan a change\"\n+ links: []",
          "project": "beta",
          "record": {
            "id": "beta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "state": "pending",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0",
          "summary": "Review this item",
          "summary_hash": "decision-fingerprint"
        }
      ],
      "drift": [
        {
          "choices": [
            "adopt",
            "overwrite"
          ],
          "detected_at": "1796334747",
          "doc_id": "beta#policy",
          "external_digest": "f447e38b02f6f79c2513b053fb205d944e3efff42808d3b319a14341b26025b0",
          "project": "beta"
        }
      ],
      "holds": [
        {
          "project": "beta",
          "reason": "Owner review",
          "record": {
            "id": "beta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "since": "2026-12-03T21:52:27Z",
          "target": "beta#item-0",
          "who": "engine"
        }
      ],
      "needs_check": [
        {
          "attempt": 0,
          "commit_sha": null,
          "flow_index": 0,
          "id": "check-0",
          "last_activity_at": null,
          "lease_expires_at": null,
          "lease_owner": null,
          "max_attempts": 3,
          "name": "builder.implement",
          "next_run_at": null,
          "payload_json": null,
          "project": "beta",
          "record_id": "beta#item-0",
          "role": "builder",
          "run_id": "fixture",
          "state": "needs_check",
          "team": "implementation"
        }
      ],
      "project": "beta",
      "questions": [
        {
          "asked_by_role": "builder",
          "asked_by_session": "fixture-session",
          "created_at": "2026-12-03T21:52:27Z",
          "id": "q-0",
          "kind": "question",
          "pass_up_note": "Owner input requested",
          "project": "beta",
          "question": "Which test?",
          "record": {
            "id": "beta#item-0",
            "kind": "epic",
            "status": "open",
            "title": "item-0"
          },
          "record_id": "beta#item-0",
          "state": "passed",
          "step": {
            "flow_index": 0,
            "id": "gate-0",
            "name": "gate:approve",
            "role": "person",
            "state": "awaiting_approval"
          },
          "step_id": "gate-0"
        }
      ],
      "stuck_sessions": [
        {
          "continues": 3,
          "evidence": "3 continues without progress; no leased step; last call at 2026-12-03T21:52:27Z.",
          "harness": "fixture-harness",
          "id": "fixture-session",
          "identity": "fixture-agent",
          "kind": "stuck_session",
          "last_call_at": "2026-12-03T21:52:27Z",
          "machine": "fixture-machine",
          "project": "beta",
          "reason": "no_progress",
          "record_id": null,
          "role": "builder",
          "session_id": "fixture-session",
          "step_id": null,
          "stopped_at": "2026-12-03T21:52:27Z"
        }
      ],
      "waiting_spec_rows": [
        {
          "created_at": "2026-12-03T21:52:27Z",
          "fields_json": "{\"title\":\"spec-0\"}",
          "frozen_digest": null,
          "hold_json": null,
          "id": "beta#spec-0",
          "kind": "spec_row",
          "links_json": "[]",
          "project": "beta",
          "run_id": null,
          "status": "open",
          "team": null,
          "updated_at": "2026-12-03T21:52:27Z",
          "version": 1,
          "workflow": null
        }
      ]
    }
  ],
  "totals": {
    "approvals": 3,
    "drift": 3,
    "holds": 3,
    "needs_check": 3,
    "questions": 3,
    "stuck_sessions": 3,
    "waiting_spec_rows": 3
  }
}
```

## Rust gate

- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` passed.
- `cargo test --workspace` passed, 579 tests, 0 failures, 2 ignored.
- `bash scripts/verify.sh` printed `VERIFY OK 1089 tests (default 579 + failpoint 510)`.

The first full-script run overlapped another macOS gate using the same
launchd test label. The retry passed with the packaging test intact.
