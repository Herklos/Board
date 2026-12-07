# PL-98 effective permissions — resume 3

Branch base: `7bde2246bb717adc92ae64958664808050475500`.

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

7. **Decided — scoped fixture and example grants.** See DN-124.

**Visibility question.** Should agent sessions see only items that share a
domain with their scope? Recommend keeping existing visibility until the owner
has defined how shared references and cross-domain coordination work. DN-123
records the question.

## Fixture triage

The table covers all 23 failures from the prior workspace run. Category a had
no failures. D7-3 is tested separately by
`example_default_domain_can_claim_and_submit_engine_created_product_drafts`.

| Test | Category | Fix applied |
| --- | --- | --- |
| `failed_call_leaves_store_unchanged_and_retry_succeeds_once` | c + D7-2 | Set the direct task to code; grant learning, coordinate or land only in the fault-injection case that needs it. |
| `planner_session_can_claim_next` | c | Set the direct fixture membership to code. |
| `bad_evidence` | c + D7-2 | Set phase membership and grant roadmap_phase in test-local code. |
| `roadmap_planning_files_tasks_end_to_end` | c + D7-2 | Set phase membership and grant roadmap_phase in test-local code. Use a code+growth source and assert inherited domains. |
| `spec_change_approval_unblocks_task` | c | Set the direct task and spec-row memberships to code. |
| `two_projects_are_isolated` | c | Set the direct fixture membership to code. |
| `approval_stands_when_the_adapter_is_down_and_publishes_once` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `approved_override_is_local_to_its_consuming_project` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `approving_a_successor_supersedes_the_old_decision` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `canon_is_source_order_independent_and_drops_whole_sections` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `each_kind_round_trips_and_a_gap_is_refused` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `export_is_deterministic_and_a_pending_design_is_not_exported` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `guards_refuse_and_a_bad_submit_does_not_publish` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `inherited_persona_freezes_and_survives_without_its_source` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `product_trio_is_independent_for_strategist_and_designer` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `proposed_reports_drifted_when_the_base_moved` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `task_claim_freezes_approved_canon_for_builder_review_and_reopen` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `loop_limit_then_human` | c | Set the direct fixture membership to code. |
| `kc12_hostile_text_is_data_and_changes_nothing` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `kc12_owner_file_route_and_call_surface` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `papercut_inherits_domains_and_triages_before_owner_approval` | b + D7-2 | Enroll builder and triage sessions in code and ops; add the papercut write to test-local code. |
| `pm_roles_keep_independence_for_roadmapper_and_releaser` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |
| `release_prepare_refuses_unfinished_work_and_release_run_files` | D7-1 | Use the built-in catalog; keep the example roles, kinds and workflows. |

Refusal coverage: the real-daemon domain tests retain explicit missing-domain
and missing-write refusals, including legacy session scope, read visibility,
and successful union writes. The linked learning and papercut regression checks
both missing kind grants against an `ops` source and proves no new records.
The workflow-file and product-revision regressions check missing kind grants
on their respective authorization paths. No assertions were weakened or removed.

## Workflow filing and product proposals

A workflow file entry uses the source record's domain list even if evidence
contains a different list. It falls back to the project default only for an
empty legacy membership. The executor checks the child kind independently in
each inherited domain before writing children; denial rolls back the workflow
transition. The workflow entry itself is a configured system action authorized
by the workflow; this does not add child kinds to any session's direct write cap.

The revision regression checks that the target domain refusal precedes product
field/reference guards. A permitted target can supersede an approved decision
in another domain; the reference neither expands nor restricts the allowance.

## Example catalog

Catalog diff against the branch base:

```diff
 # code
-    grants: {tools: [read, write, shell, test], reads: [spec_row, task, decision], writes: [task]}
+    grants: {tools: [read, write, shell, test], reads: [spec_row, task, decision], writes: [task, spec_row, vision, persona, design, experience, decision]}
 # growth
-    grants: {tools: [read, write], reads: [idea, epic, task], writes: [idea, task]}
+    grants: {tools: [read, write, test], reads: [idea, epic, task], writes: [roadmap_phase, epic, milestone, risk, idea, task]}
 # security
-    grants: {tools: [read, write, test], reads: [risk, spec_row, task], writes: [risk, task]}
+    grants: {tools: [read, write, test], reads: [risk, spec_row, task], writes: [roadmap_phase, epic, milestone, risk, idea, task]}
```

Code's `spec_row` keeps `spec-change` writable. Growth's `test` enables
independent verification in `roadmap-change`. Growth and security add only the
missing writable kinds declared by `roadmap-change`; both already grant `task`.
The five kinds added on this resume cover the documented product draft flow: the
strategist submits `vision`, `persona` and `decision`; the designer submits
`design` and `experience`. Engine-created drafts with no explicit domains
start in `code`, the example's default. Yes, a writer with the matching role
and default-domain scope can now claim and submit all five kinds. No tools,
read grants or role caps changed on resume.

## Tagged real-daemon loops

[Daemon log](/private/tmp/pl98-logs/daemon-loops-scopes.log). The daemon used a
throwaway HOME and a kernel-assigned port. The probe checked persisted session
memberships. Code used `spec-change`, product used
`product-change`. Growth, security and ops used the shipped grants with a
fixture-local task workflow (coding steps plus an owner gate), so every loop
includes an actual agent claim and submit as well as independent verification
and owner approval. These three probes do not claim to test the example
roadmap/release workflows. Every run closed as `done`.

| Domain | Record | Writer/verifier domains | Record/run final state | Forced refusal |
| --- | --- | --- | --- | --- |
| code | `example#rec-9b80b724695d7725` | code/code | approved / done | None provoked. |
| product | `example#rec-270839ed13d15f79` | product/product | approved / done | `domain_not_held`: code-only strategist tried to claim the product item. |
| growth | `example#rec-98c39c36565f4487` | growth/growth | done / done | None provoked. |
| security | `example#rec-0331629d40ef7b22` | security/security | done / done | None provoked. |
| ops | `example#rec-530477b1e48e8fa9` | ops/ops | done / done | `domain_grant_denied`: code-only releaser tried to write `example#rec-7c6cbaa416767921`. |

## Verification

The code passed the gate below. The same ordered gate is replayed after
committing this report and the plan updates, with final-commit logs in
`/private/tmp/pl98-logs/final/`.

| Stage | Output |
| --- | --- |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --features failpoints -- -D warnings` | Exit 0 |
| `cargo test --workspace` | 685 passed; 0 failed; 2 pre-existing ignored |
| `cargo test -p hboard --features failpoints` | 587 passed; 0 failed; 2 pre-existing ignored |
| `bash scripts/verify.sh` | `VERIFY OK 1272 tests (default 685 + failpoint 587)` |
| `cargo test -p hboard --test w13_first_run` ×20 | 16 passed each; 320 total; 0 failed |
| `cargo test -p hboard --test b1_readme` (last) | 4 passed; 0 failed |

The known sandbox-sensitive macOS test
`n7_packaging::launchd_restarts_the_daemon_it_started` passed. No environment
failures were excluded.

The local history is a fast-forward from the recorded base. The remote
ref check could not authenticate to GitHub in this session. A local pass
alone is not permission to write `.stop-ok`.

## Open questions

- DN-123: should session visibility depend on a shared domain? Existing reads
  and lists remain unchanged.
- DN-125: should a write-required step refuse claim if the role and item domains
  cannot authorize submission? Keep read-only and verifier leases independent of
  this proposed check. No claim behavior was added for this question.
