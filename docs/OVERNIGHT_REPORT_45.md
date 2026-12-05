# PL-98 verification and owner decision required

The PL-98 branch is based on origin/main at
`7bde2246bb717adc92ae64958664808050475500`. The workspace triage found
pre-existing fixtures outside the scope of decision D5. The branch stops at
that decision gate.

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

5. **Decided — scoped fixture updates.** Omit the shipped domain catalog
   from unrelated whole-directory copies (a), give sessions full membership
   for deliberately multi-domain claims (b), and set explicit valid domains
   on direct store fixtures with legacy default membership (c).
6. **Decided — workflow child inheritance.** Workflow file entries inherit
   the source item's domains and must check allowance to write the child's kind
   on those domains. Filing without a source keeps the project default.

**Visibility question.** Should agent sessions see only items that share a
domain with their scope? Recommend keeping existing visibility until the owner
has defined how shared references and cross-domain coordination work. DN-123
records the question.

## Permission paths

| Path | Check |
| --- | --- |
| `claim_next_inner`, queued and verifying selection, `peek_work` and `wait_for_work` | Added full-membership gating to the shared eligibility paths, and an explicit refusal for by-ID claims. There is no existing suitable hint field, so the queue response carries no skipped-domain count. |
| `submit_inner` and `can_write_product` | Submit checks the domain's `write` category and record kind after lease and product-role checks. A directly following workflow file entry also checks the kind it creates. The existing product-role predicate is unchanged. |
| Workflow `file` executor | Currently uses evidence domains or the catalog default. Source inheritance and the allowance check at execution remain pending under D6. |
| `verify_inner` | Added the `test` allowance. Workflow role, self-verification and family independence checks still apply. |
| `request_approval_inner` and `decide_approval_inner` | Added the papercut kind check for triage. Ordinary approval requests remain lease-gated. Owner decisions remain owner-authorized. |
| `add_fact_inner` | Added the item's kind allowance. The fact subtype and judgement checks remain in force. |
| Product proposal, owner record-change proposal and record creation | Added the `write` tool and kind checks for an agent revising an existing document after its existing product-role check. Proposal references do not contribute domains to the target check. A new document with no target keeps role authorization at filing. Owner HTTP creation, owner proposals and owner batch filing remain owner-authorized. |
| Linked learning and papercut creation | Added checks for `learning` and `papercut` on a source item. Unlinked creation keeps existing behavior. |
| `answer_question`, `pass_up`, `landing_acquire`, `landing_record` | Added item allowances for `coordinate` and `land` while retaining the existing role and workflow checks. |
| `board_tools_for`, MCP `ToolGate`, role metadata, grants generation and doctor | Inspected and kept the existing role-derived behavior. The item allowances are evaluated inside the engine transactions. |
| `read_item`, `list_items`, owner detail, join, heartbeat and ask | Existing visibility and call authorization retained. Catalog projection still supplies all three grant arrays. |
| SQLite `session_domains` and `agent_domains` | Membership storage is unchanged. The engine resolves a legacy session's empty stored scope to the default. |

Workflow file entries currently use evidence-supplied domains or fall
back to the project default. The executor does not check the child's kind
itself. The check in submit covers a directly following entry. D6 implementation
and regression tests are pending.

An agent revision loads the target document and checks its domains before
processing proposal links or running product guards. Mere references do not
enter that allowance check, and a decision's `supersedes` field changes the
referenced decision only at owner approval.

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

| Domain | Dedicated tagged loop result |
| --- | --- |
| `code` | Pending. The checkpoint demonstrated builder submit and independent reviewer verification on a coding task. |
| `product` | Pending. |
| `growth` | Pending. |
| `security` | Pending. |
| `ops` | Pending. |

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
| `cargo test --workspace --no-fail-fast` on the resumed branch | 657 passed, 23 failed across eight targets, 2 ignored. The config error documentation target passed all 7 tests. The launchd restart test passed. |
| Domain config, pure permission and claim tests | 7 passed. The permission test enumerates 65³ × 7 × 2 = 3,844,750 cases and checks reversed domain order, including absent and explicitly empty grants. |
| Real-daemon domain target | 4 passed on the updated code |
| Existing absent-catalog loop | `m1::two_families_accept_one_task` passed unchanged in the workspace run |
| Failpoint test sweep, remaining full verification script stages, 20 first-run repeats and final README run | Pending at this checkpoint. The workspace run included and passed the launchd restart test. |

## Workspace triage

The table classifies each test by its first observed failure. Counts are
0 in a, 1 in b, 7 in c and 15 outside D5. All assertions
and fixtures are unchanged (the resume commit changes only this report).
Category c changes listed below address the first failure only. Later calls
in the roadmap and atomicity tests can encounter separate catalog refusals.

| Test | File | D5 | Failure and fixture change needed |
| --- | --- | --- | --- |
| `failed_call_leaves_store_unchanged_and_retry_succeeds_once` | `crates/hboard/tests/c2_atomic.rs` | c | The direct task fixture is stored in `default`. The unfiltered claim skips it and consumes zero keys. Set its membership to `code`. |
| `planner_session_can_claim_next` | `crates/hboard/tests/c3_config.rs` | c | The planner sees no step from the direct `default` record. Set its membership to `code`. |
| `bad_evidence` | `crates/hboard/tests/c7_entries.rs` | c | Explicit claim returns `domain_not_held` on a direct phase fixture. Set its membership to `code` to restore the claim. Submitting the phase then needs a grant for `roadmap_phase`. |
| `roadmap_planning_files_tasks_end_to_end` | `crates/hboard/tests/c7_entries.rs` | c | The queued claim skips the direct `default` phase and returns a null step. Set its membership to `code` to restore the claim. Submitting the phase then needs a grant for `roadmap_phase`. |
| `spec_change_approval_unblocks_task` | `crates/hboard/tests/c7_entries.rs` | c | Claim skips the direct `default` task before evaluating the spec guard. Set the task and spec-row memberships to `code`. |
| `two_projects_are_isolated` | `crates/hboard/tests/c8_projects.rs` | c | Claim returns `domain_not_held` for a direct `default` task. Set the direct tasks' memberships to `code`. |
| `approval_stands_when_the_adapter_is_down_and_publishes_once` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `design` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `approved_override_is_local_to_its_consuming_project` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `persona` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `approving_a_successor_supersedes_the_old_decision` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `decision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `canon_is_source_order_independent_and_drops_whole_sections` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `vision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `each_kind_round_trips_and_a_gap_is_refused` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `vision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `export_is_deterministic_and_a_pending_design_is_not_exported` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `design` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `guards_refuse_and_a_bad_submit_does_not_publish` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `decision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `inherited_persona_freezes_and_survives_without_its_source` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `persona` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `product_trio_is_independent_for_strategist_and_designer` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `vision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `proposed_reports_drifted_when_the_base_moved` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `design` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `task_claim_freezes_approved_canon_for_builder_review_and_reopen` | `crates/hboard/tests/d1_product.rs` | None | Submit denies `vision` with `domain_grant_denied`. A single-domain engine-created draft uses `code` and the fixture loads the catalog directly. |
| `loop_limit_then_human` | `crates/hboard/tests/f2_conformance.rs` | c | The claim skips the direct `default` task and submit returns `not_holder`. Set the task's membership to `code`. |
| `kc12_hostile_text_is_data_and_changes_nothing` | `crates/hboard/tests/kc12_hostile_text.rs` | None | `domain_grant_denied` for linked learning on a single-domain `code` source. The fixture loads the catalog directly. Membership changes alone cannot supply the learning grant. |
| `kc12_owner_file_route_and_call_surface` | `crates/hboard/tests/kc12_hostile_text.rs` | None | The linked learning response lacks a result ID. The HTTP fixture loads the catalog directly and files the source via HTTP in `code`. Membership changes alone cannot supply the learning grant. |
| `papercut_inherits_domains_and_triages_before_owner_approval` | `crates/hboard/tests/kc12_hostile_text.rs` | b | Claim returns `domain_not_held`. Give the builder and triage sessions `code,ops`. The subsequent linked papercut write also needs a grant for `papercut`, which neither domain supplies. |
| `pm_roles_keep_independence_for_roadmapper_and_releaser` | `crates/hboard/tests/pl20_pm.rs` | None | Submit returns `domain_grant_denied` for an engine-filed `epic` in `code`. The fixture loads the catalog directly. |
| `release_prepare_refuses_unfinished_work_and_release_run_files` | `crates/hboard/tests/pl20_pm.rs` | None | Submit returns `domain_grant_denied` for an engine-filed `release` in `code`. The fixture loads the catalog directly. |

**Owner decision needed.** Extend category a to let legacy non-domain tests
load the example roles, kinds and workflows with the built-in unrestricted
catalog whether they currently copy the directory or load it directly.
For tests that deliberately exercise domain inheritance, allow a test-local
catalog containing the required kinds. This would preserve the checks for
independence, sanitization and proposal behavior while keeping the restricted
shipped examples and explicit regressions for domain permissions.

No fixture updates were applied at this decision gate. The D6 code and
regressions, product reference regression, five dedicated daemon loops and
remaining gates are pending. Main was not advanced and no `.stop-ok` was
written.
