# Work order 23 — PL-32 canon selection and injection

HBoard now selects approved product context for tasks and epics. A task freezes the selected sections, drops, drift flags, document and revision ids, and digests at its first claim. The builder and reviewer receive the same snapshot. Owner reopen allows the next claim to take a fresh snapshot.

The starting tip was `018c01e`. The product kinds and approved mirror were present. The integration base is `24c9b84` (UI-11). The assigned worktree was `/Users/user/.t3/worktrees/Board/t3-4a3cd04a-35646a925ecf16e8`.

```text
$ git log origin/main --oneline -8
018c01e N3: add questions up a chain at migration 12
002ebb1 PL-30 to PL-34: add product documents, the product workflow, and design tokens
fb27aa0 PL-20: add project-management kinds, links, guards, and reads
faafc7d WO-22: record the work-loop decisions and the overnight report
39aa0b0 PL-75: put the work-loop paragraph in every role skill
5302a87 PL-70 to PL-74: keep a session working until the queue is empty
05d3148 Report work order 19: routing, drift, and the backup mirror
401a6b7 PL-12 to PL-15: route content, detect drift, and mirror backups
```

## Decisions and UI request

- DN-93 records the approved-mirror and drift rules. DN-94 records selection priority, ties, links, and epic and tag matching.
- DN-95 records the budget. The project default is 4,000. Each section costs the ceiling of its trimmed UTF-8 byte length divided by four. Structured fields use their JSON text when needed. Metadata is outside the budget. A section that cannot fit is recorded as dropped and can leave room for a later section.
- DN-96 records the freeze and reopen behavior. DN-97 records read access and the builder-to-strategist note handoff.
- The appended [PL-32 UI request](../../app/docs/UI_API_REQUESTS.md#pl-32-canon-preview) defines the owner/builder preview, response fields, drop and drift indicators, and task filing inputs.

## Tests

Hermetic tests cover deterministic selection under different source orders, section-budget boundaries, approved-only reads and drift exclusion, role refusals through HTTP and the MCP shim, matching builder and reviewer snapshots, successor approval, and owner reopen. The transaction fault-injection table covers the task filing path with canon metadata.

### Gate tail

The full Rust gate passed before the UI-11 rebase. The rebase brought in app files only and preserved the tested Rust changes.

```console
$ cargo fmt --all -- --check && bash scripts/verify.sh
== build + cargo test --workspace
   tests: 499 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 431 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 930 tests (default 499 + failpoint 431)
```

## Daemon check

The example project ran against a temporary home and SQLite database. The daemon chose its port. The project's `canon.vision_always_on` was true with a 4,000-token budget. `$OWNER` holds the UI cookie, `$CRITIC` holds the critic token, and `$URL` holds the printed address with the HTTP scheme. The approval ids and summary hashes came from `GET /v1/needs-you`. The final response is projected to show revision ids and section order.

```console
$ hboard daemon  # temporary home, listen: 127.0.0.1:0
listening on 127.0.0.1:51285
$ hboard token create --role critic --machine pl32 --project default
token: [omitted]
project: default
$ curl -fsS -H "Authorization: Bearer $CRITIC" "$URL/v1/call/join" -H 'Content-Type: application/json' -d '{"harness":"terminal","model":"gpt-5","team":"design","role":"critic"}'
{"ok":true,"result":{"granted_tools":["join","claim_next","heartbeat","request_approval","record_learning","read_item","list_items","add_fact","ask","verify"],"lease":{"inactivity_secs":2400,"lease_build_secs":7200,"lease_review_secs":1800},"session_id":"sess-d5be9842f161f5d9"}}
$ curl -fsS -b "$OWNER" "$URL/v1/records" -H 'Idempotency-Key: epic' -H 'Content-Type: application/json' -d '{"kind":"epic","title":"Offline drafts","criterion":"Keep drafts across app restarts","workflow":"roadmap-change","fields":{"tags":["offline"]}}'
{"ok":true,"result":{"entered_after":"draft","record_id":"default#rec-f7f2d7381086fe37","run_id":"run-60f2c0dba5798ab6","step_id":"step-443d4f969fd90acc","workflow":"roadmap-change"}}
$ curl -fsS -b "$OWNER" "$URL/v1/documents" -H 'Idempotency-Key: vision' -H 'Content-Type: application/json' -d '{"kind":"vision","body":"Keep work available.","fields":{"statement":"Keep work available.","principles":["Keep drafts offline."],"non_goals":["Live collaboration."]}}'
{"ok":true,"result":{"kind":"vision","record_id":"default#rec-b2366465edc0521a","run_id":"run-25057dd9d85758ad","step_id":"step-9daa7012e486a92b","workflow":"product-change"}}
$ curl -fsS -H "Authorization: Bearer $CRITIC" "$URL/v1/call/claim_next" -H 'Content-Type: application/json' -d '{"session_id":"sess-d5be9842f161f5d9","record_id":"default#rec-b2366465edc0521a"}'
{"ok":true,"result":{"flow_index":0,"lease_expires_at":"2026-12-02T21:21:49Z","record_id":"default#rec-b2366465edc0521a","role":"strategist","state":"verifying","step_id":"step-9daa7012e486a92b"}}
$ curl -fsS -H "Authorization: Bearer $CRITIC" "$URL/v1/call/verify" -H 'Content-Type: application/json' -d '{"session_id":"sess-d5be9842f161f5d9","step_id":"step-9daa7012e486a92b","decision":"accept","note":"Reviewed."}'
{"ok":true,"result":{"decision":"accept","queue":{"claimable":0},"state":"accepted","step_id":"step-9daa7012e486a92b","verdict_id":"verd-c971be439d48dec0"}}
$ curl -fsS -b "$OWNER" "$URL/v1/approvals/appr-2539cfe99b74b770/decide" -H 'Content-Type: application/json' -d '{"decision":"approve","summary_hash":"9a06be986aafb5ee59140373745dc10779f4adea3b5e295d69276451e517320c"}'
{"approval_id":"appr-2539cfe99b74b770","ok":true,"state":"approved","step_state":"accepted"}
$ curl -fsS -b "$OWNER" "$URL/v1/documents" -H 'Idempotency-Key: decision' -H 'Content-Type: application/json' -d '{"kind":"decision","body":"## Choice\nKeep draft writes local.","fields":{"context":"Connections drop.","decision":"Write drafts locally.","consequences":"Sync can lag.","cites":["default#rec-f7f2d7381086fe37"]}}'
{"ok":true,"result":{"kind":"decision","record_id":"default#rec-514d0aaccbad1b96","run_id":"run-da1949a4e938a4f9","step_id":"step-8789e651e951d50b","workflow":"product-change"}}
$ curl -fsS -H "Authorization: Bearer $CRITIC" "$URL/v1/call/claim_next" -H 'Content-Type: application/json' -d '{"session_id":"sess-d5be9842f161f5d9","record_id":"default#rec-514d0aaccbad1b96"}'
{"ok":true,"result":{"flow_index":0,"lease_expires_at":"2026-12-02T21:21:49Z","record_id":"default#rec-514d0aaccbad1b96","role":"strategist","state":"verifying","step_id":"step-8789e651e951d50b"}}
$ curl -fsS -H "Authorization: Bearer $CRITIC" "$URL/v1/call/verify" -H 'Content-Type: application/json' -d '{"session_id":"sess-d5be9842f161f5d9","step_id":"step-8789e651e951d50b","decision":"accept","note":"Reviewed."}'
{"ok":true,"result":{"decision":"accept","queue":{"claimable":0},"state":"accepted","step_id":"step-8789e651e951d50b","verdict_id":"verd-fe525a9badb4a885"}}
$ curl -fsS -b "$OWNER" "$URL/v1/approvals/appr-283d3cd8263423c2/decide" -H 'Content-Type: application/json' -d '{"decision":"approve","summary_hash":"e8dd304f5fa4576dace1e01504cc9e71e89ded8f46af85c7d6dd7de4a62193c9"}'
{"approval_id":"appr-283d3cd8263423c2","ok":true,"state":"approved","step_state":"accepted"}
$ curl -fsS -b "$OWNER" "$URL/v1/canon/preview?task=default%23rec-f7f2d7381086fe37" | jq '{record_id, frozen, canon: (.canon | {budget_tokens, used_tokens, dropped, drifted, extracts: [.extracts[] | {kind, revision_id, section, tokens}]})}'
{
  "canon": {
    "budget_tokens": 4000,
    "drifted": [],
    "dropped": [],
    "extracts": [
      {
        "kind": "vision",
        "revision_id": "rev-da89ad5f8056e95a",
        "section": "non_goals",
        "tokens": 6
      },
      {
        "kind": "vision",
        "revision_id": "rev-da89ad5f8056e95a",
        "section": "principles",
        "tokens": 6
      },
      {
        "kind": "decision",
        "revision_id": "rev-b2a39219a0d708ac",
        "section": "body/1",
        "tokens": 9
      },
      {
        "kind": "decision",
        "revision_id": "rev-b2a39219a0d708ac",
        "section": "consequences",
        "tokens": 4
      },
      {
        "kind": "decision",
        "revision_id": "rev-b2a39219a0d708ac",
        "section": "context",
        "tokens": 5
      },
      {
        "kind": "decision",
        "revision_id": "rev-b2a39219a0d708ac",
        "section": "decision",
        "tokens": 6
      }
    ],
    "used_tokens": 36
  },
  "frozen": false,
  "record_id": "default#rec-f7f2d7381086fe37"
}
```

## Scope

Schema stays at 12 and canon uses the existing freeze event. The task page, cross-project canon inheritance, and adapter changes were outside PL-32.
