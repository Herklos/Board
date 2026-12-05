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

The resume adds exactly one line change to the catalog:

```diff
-    grants: {tools: [read, write, shell, test], reads: [spec_row, task, decision], writes: [task, spec_row]}
+    grants: {tools: [read, write, shell, test], reads: [spec_row, task, decision], writes: [task, spec_row, vision, persona, design, experience, decision]}
```

The five added kinds cover the documented product draft flow only: the
strategist submits `vision`, `persona` and `decision`; the designer submits
`design` and `experience`. Engine-created drafts with no explicit domains
start in `code`, the example's default. Yes, a writer with the matching role
and default-domain scope can now claim and submit all five kinds. No tools,
read grants or role caps changed on resume.

## Tagged real-daemon loops

[Daemon log](/private/tmp/pl98-logs/daemon-loops.log). The daemon used a throwaway
HOME and a kernel-assigned port. Code used `spec-change`, product used
`product-change`. Growth, security and ops used the shipped grants with a
fixture-local task workflow (coding steps plus an owner gate), so every loop
includes an actual agent claim and submit as well as independent verification
and owner approval. These three probes do not claim to test the example
roadmap/release workflows. Every run closed as `done`.

| Domain | Record | Writer/verifier domains | Record/run final state | Forced refusal |
| --- | --- | --- | --- | --- |
| code | `example#rec-e63631a2c44fc7ae` | code/code | approved / done | None provoked. |
| product | `example#rec-61457a8b16bb5ffb` | product/product | approved / done | `domain_not_held`: code-only strategist claimed the product item. |
| growth | `example#rec-29b783354ca98e14` | growth/growth | done / done | None provoked. |
| security | `example#rec-508427a322f18301` | security/security | done / done | None provoked. |
| ops | `example#rec-58c1fac3673f9949` | ops/ops | done / done | `domain_grant_denied`: code-only releaser wrote `example#rec-31340b1e4e84fb80`. |

## Verification

Final gate pending. See the run logs in `/private/tmp/pl98-logs/`.

## Open questions

- DN-123: should session visibility depend on a shared domain? Existing reads
  and lists remain unchanged.
- DN-125: should a write-required step refuse claim if the role and item domains
  cannot authorize submission? Keep read-only and verifier leases independent of
  this proposed check. No claim behavior was added for this question.
