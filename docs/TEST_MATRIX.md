# TEST MATRIX — section 19 names of the original prompt

| Section 19 name | File | Status |
|---|---|---|
| two_families_accept_one_task | crates/hboard/tests/m1.rs | pass |
| same_family_verifier_refused | crates/hboard/tests/m1.rs | pass |
| builder_cannot_verify_own_work | crates/hboard/tests/m1.rs | pass |
| claim_before_join_refused | crates/hboard/tests/m1.rs | pass |
| unapproved_spec_row_blocks_claim | crates/hboard/tests/f2_conformance.rs | pass |
| bar_is_frozen | crates/hboard/tests/m1.rs | pass |
| stale_verdict_ignored | crates/hboard/tests/f2_conformance.rs | pass |
| any_call_renews_lease | crates/hboard/tests/m1.rs | pass |
| idempotent_replay | crates/hboard/tests/m1.rs | pass |
| claim_survives_restart | crates/hboard/tests/f2_conformance.rs | pass |
| role_grants_enforced | crates/hboard/tests/m1.rs | pass |
| no_person_only_tool_names | crates/hboard/tests/f1_boundary.rs | pass |
| spec_change_needs_ui_button | crates/hboard/tests/f1_boundary.rs | pass |
| role_token_cannot_approve | crates/hboard/tests/f1_boundary.rs | pass |
| ui_secret_cannot_call_tools | crates/hboard/tests/f1_boundary.rs | pass |
| ui_refuses_outside_tailnet | crates/hboard/tests/f1_boundary.rs + crates/hboard/tests/m6.rs | pass |
| summary_hash_checked | crates/hboard/tests/f2_conformance.rs | pass |
| validator_rejects_bad_config | crates/hboard/tests/f2_conformance.rs | pass |
| loop_limit_then_human | crates/hboard/tests/f2_conformance.rs | pass |
| two_rejects_same_clause_hold | crates/hboard/tests/f2_conformance.rs | pass |
| html_is_escaped | crates/hboard/tests/m2.rs | pass |
| examples_validate | crates/hboard/tests/m2.rs | pass |
| silent_session_goes_to_needs_check | crates/hboard/tests/m3.rs | pass |
| lease_expiry_goes_to_needs_check | crates/hboard/tests/f2_conformance.rs | pass |
| sweeper_is_idempotent | crates/hboard/tests/m3.rs | pass |
| needs_check_inspect_path | crates/hboard/tests/f2_conformance.rs | pass |
| hold_blocks_claims | crates/hboard/tests/m3.rs | pass |
| reopen_and_withdraw | crates/hboard/tests/m3.rs | pass |
| refreeze_makes_verdicts_stale | crates/hboard/tests/f2_conformance.rs | pass |
| scheduled_run_only_enqueues | crates/hboard/tests/f2_conformance.rs | pass |
| generated_reviewer_cannot_write | crates/hboard/tests/f1_grants.rs | pass |

## W9 additions

| Test | File | Status |
|---|---|---|
| tools_list_matches_the_shared_table | crates/hboard/tests/w9_tools.rs | pass |
| every_granted_tool_is_in_tools_list | crates/hboard/tests/w9_tools.rs | pass |
