# PL-98 checkpoint

The implementation and verification evidence are on `pl-98-effective-permission`.
The task is blocked on how to reconcile the strict claim requirement with the
instruction to leave existing tests unchanged. The base is origin/main at
`7bde2246bb717adc92ae64958664808050475500`. Main was not advanced.

## Owner decisions recorded

1. **Decided — union.** The allowance is the union of the item's domains, capped
   by the existing role authorization. Claims require the session to hold every
   item domain. Empty or missing session memberships mean the project default
   only.
2. **Decided — existing read visibility.** The domain `reads` list documents
   intent. It stays in the catalog wire output. Item reads, lists and the tool
   roster retain their existing behavior. Domain checks happen at call time.
3. **Decided — recognize `land`.** Unknown tool category names still return
   E-CFG-072.
4. **Decided — allow explicitly empty grants.** Omitted `grants` leaves the role
   cap unfiltered. A present block has empty lists wherever they are omitted.
   E-CFG-077 is retired.

**New owner decision.** The unchanged test
`kc12_hostile_text::papercut_inherits_domains_and_triages_before_owner_approval`
explicitly claims a `code,ops` item with a builder whose stored scope is only
`code`. It unwraps that call as a required success. The new strict claim
rule requires `domain_not_held` for exactly that case, even if the example
grants change. Recommend authorizing fixture updates for pre-existing tests
that need a wider token or explicit record memberships. In this papercut test,
give the builder and triage session both domains and retain the existing
assertions about domain inheritance, triage and approval. Leave the new
negative claim coverage in place.

The other failures also include direct store fixtures with `default` record
memberships in a catalog whose default is `code`, and product or release
fixtures that rely on the default `code` domain for unrelated workflows.
They are listed below. No pre-existing test assertion was removed except the
E-CFG-077 case in `domain_errors_name_the_setting_and_use_stable_codes`.
The new catalog test checks omitted grants, empty grants and `land`. Golden
files were untouched.

**Visibility question.** Should agent sessions see only items that share a
domain with their scope? Recommend keeping existing visibility until the owner
has defined how shared references and cross-domain coordination work. DN-123
records the question.

## Permission paths

| Path | Check |
| --- | --- |
| `claim_next_inner`, queued and verifying selection, `peek_work` and `wait_for_work` | Added full-membership gating to the shared eligibility paths, and an explicit refusal for by-ID claims. There is no existing suitable hint field, so the queue response carries no skipped-domain count. |
| `submit_inner` and `can_write_product` | Submit checks the domain's `write` category and record kind after lease and product-role checks. A directly following workflow file entry also checks the kind it creates. The existing product-role predicate is unchanged. |
| `verify_inner` | Added the `test` allowance. Workflow role, self-verification and family independence checks still apply. |
| `request_approval_inner` and `decide_approval_inner` | Added the papercut kind check for triage. Ordinary approval requests remain lease-gated. Owner decisions remain owner-authorized. |
| `add_fact_inner` | Added the item's kind allowance. The fact subtype and judgement checks remain in force. |
| Product proposal, owner record-change proposal and record creation | Added the `write` tool and kind checks for an agent revising an existing document after its existing product-role check. A new document with no target keeps role authorization. Owner HTTP creation, owner proposals and owner batch filing remain owner-authorized. |
| Linked learning and papercut creation | Added checks for `learning` and `papercut` on a source item. Unlinked creation keeps existing behavior. |
| `answer_question`, `pass_up`, `landing_acquire`, `landing_record` | Added item allowances for `coordinate` and `land` while retaining the existing role and workflow checks. |
| `board_tools_for`, MCP `ToolGate`, role metadata, grants generation and doctor | Inspected and kept the existing role-derived behavior. The item allowances are evaluated inside the engine transactions. |
| `read_item`, `list_items`, owner detail, join, heartbeat and ask | Existing visibility and call authorization retained. Catalog projection still supplies all three grant arrays. |
| SQLite `session_domains` and `agent_domains` | Membership storage is unchanged. The engine resolves a legacy session's empty stored scope to the default. |

Further implementation review is pending. In particular, check workflow file
entries reached through a later transition and product proposals that refer to
another item through fields, beyond direct existing-document revisions.

## Example catalog

The real-daemon run used the shipped catalog on an ephemeral port. It completed
a coding task through builder submit and independent reviewer verification. It
also verified that a releaser can read an item whose domain omits that kind,
and can add a note to a `code,ops` release while a `code` release rejects the
same write. A separate daemon regression used an omitted-grants domain and a
hostile-looking display title to check union widening and name-only JSON
errors.

| Domain | Resulting ability with the matching role and workflow |
| --- | --- |
| `code` | Builder can submit tasks and reviewer can verify. The spec workflow also has the `spec_row` kind it needs. Release writes are denied on code-only items. |
| `product` | Strategist and designer retain the existing product write caps for vision, decisions, personas, design and experience. Critic keeps verification. |
| `growth` | Roadmap drafters can write the kinds supported by `roadmap-change` and challenger can verify. |
| `security` | Supports task build and verification and the kinds used by `roadmap-change`. |
| `ops` | Supports release writes, challenger verification and task writes for authorized workflow roles. |

The non-coding workflow findings follow from catalog and workflow inspection.
Their full individual loops were not run against items explicitly tagged with
each domain.

The example grant changes were:

```diff
-code writes: [task]
+code writes: [task, spec_row]
-growth tools: [read, write]
+growth tools: [read, write, test]
-growth writes: [idea, task]
+growth writes: [roadmap_phase, epic, milestone, risk, idea, task]
-security writes: [risk, task]
+security writes: [roadmap_phase, epic, milestone, risk, idea, task]
```

The real daemon returned these responses. The successful claim is trimmed to
its result ID and status.

```json
{"error":{"code":"domain_not_held","next":"Use a session that holds every item domain.","rule":"Item domains [code, ops] are not all held by session domains [code]."},"ok":false}
{"ok":true,"record_id":"catalog#rec-27e15cb2b7059ae3"}
{"error":{"code":"domain_grant_denied","next":"Use an item whose domains grant this operation.","rule":"Write kind \"release\" is denied on item domains [code]."},"ok":false}
```

## Verification

| Gate | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed |
| Workspace Clippy and failpoint Clippy with warnings denied | Both passed |
| Workspace tests with `--no-fail-fast` | 655 passed, 24 failed, 2 ignored. The config error documentation failure was subsequently fixed and its target reran with 7 passing tests. |
| Domain config, pure permission and claim tests | 7 passed. The permission test enumerates 65³ × 7 × 2 = 3,844,750 cases and checks reversed domain order, including absent and explicitly empty grants. |
| Real-daemon domain target | 4 passed on the updated code |
| Existing absent-catalog loop | `m1::two_families_accept_one_task` passed unchanged in the workspace run |
| Failpoint test sweep, remaining full verification script stages, 20 first-run repeats and final README run | Pending at this checkpoint. The workspace run included and passed the launchd restart test. |

The failing workspace targets were `c2_atomic`, `c3_config`, `c7_entries`,
`c8_projects`, `d1_product`, `f2_conformance`, `kc12_hostile_text`, `pl20_pm`
and `config_errors`. The latter now passes on its own. No remaining failure
has been classified as environmental. The plan remains open and no
`.stop-ok` was written.
