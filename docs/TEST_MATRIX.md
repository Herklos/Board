# TEST MATRIX — section 19 names of the original prompt

| Section 19 name | File | Status |
|---|---|---|
| override_is_applied_at_daemon_start | crates/hboard/tests/wo28_timing.rs | pass |
| get_settings_shows_pending_restart_only_when_value_differs_from_running | crates/hboard/tests/wo28_timing.rs | pass |
| patch_changes_a_listed_key_and_records_an_event | crates/hboard/tests/wo28_timing.rs | pass |
| patch_refuses_every_unlisted_key_with_its_code | crates/hboard/tests/wo28_timing.rs | pass |
| patch_is_all_or_nothing | crates/hboard/tests/wo28_timing.rs | pass |
| patch_requires_owner_credential_and_origin | crates/hboard/tests/wo28_timing.rs | pass |
| reset_restores_the_file_value | crates/hboard/tests/wo28_timing.rs | pass |
| replay_is_idempotent_and_changed_body_conflicts | crates/hboard/tests/wo28_timing.rs | pass |
| new_lease_uses_the_changed_duration | crates/hboard/tests/wo28_timing.rs | pass |
| sweeper_uses_the_overridden_inactivity_window | crates/hboard/tests/wo28_timing.rs | pass |
| approval_order_uses_the_overridden_reminder_window | crates/hboard/tests/wo28_timing.rs | pass |
| device_session_uses_the_overridden_idle_window | crates/hboard/tests/wo28_timing.rs | pass |
| doctor_reports_an_override_that_differs_from_the_file | crates/hboard/tests/wo28_timing.rs | pass |
| timing_settings_and_audit_exclude_secrets_paths_and_urls | crates/hboard/tests/wo28_timing.rs | pass |
| corrupt_settings_database_falls_back_to_the_file | crates/hboard/tests/wo28_timing.rs | pass |
| role_metadata_is_optional_and_validates_unicode_length_and_type | crates/hboard-core/tests/config_errors.rs | pass |
| owner_views_project_health_and_redact_credentials | crates/hboard/tests/owner_info.rs | pass |
| settings_paths_retain_only_daemon_local_configuration | crates/hboard/tests/owner_info.rs | pass |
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

## Phase C additions (prompt 3) — last full run: cargo test --workspace, 151 passed / 0 failed, 3 consecutive runs

| Test (file) | Covers | Status |
|---|---|---|
| crates/hboard/tests/c0_bugs.rs (5 tests) | C0: verify validates before writing (B1), claim skips blocked steps (B2) | pass |
| crates/hboard/tests/c2_atomic.rs | C2: transact commit/rollback/panic, FailingStore leaves store byte-identical, idempotency keys not consumed on failure | pass |
| crates/hboard/tests/c3_config.rs | C3: daemon loads .hboard/, --check exits 2 on invalid config | pass |
| crates/hboard/tests/c4_runs.rs | C4: runs pinned to workflow snapshot, steps from flow, cron schedules fire through start_run, scheduled_run_only_enqueues | pass |
| crates/hboard/tests/c5_guards.rs | C5: guards table, verification stage (D4), submitter independence (D5), loops (D6/D7), coding_task_end_to_end | pass |
| crates/hboard/tests/c6_validator.rs (14 tests) | C6: one fixture per validator rule, file:line asserted | pass |
| crates/hboard/tests/c7_entries.rs | C7: spec_change_approval_unblocks_task, roadmap_planning_files_tasks_end_to_end, land -> awaiting_landing | pass |
| crates/hboard/tests/c8_projects.rs | C8: project_required, unknown_project, wrong_project, two_projects_are_isolated, sweeper_runs_per_project | pass |
| crates/hboard/tests/c9_web.rs (2 tests) | C9: needs-you shows holds/gate approvals/needs_check/waiting spec; hold forms need the UI cookie; HTML escaped | pass |
| real_daemon_port_zero_and_full_coding_task_over_http (crates/hboard/tests/daemon_process.rs) | C10: real binary, port 0, listening line, one reject + one accept over HTTP, run done | pass |

## C11 additions — last full run: cargo test --workspace, all pass

| Test | File | Status |
|---|---|---|
| post_records_needs_ui_cookie_and_refuses_bearer | crates/hboard/tests/c11_web.rs | pass |
| new_item_form_posts_urlencoded_redirects_and_escapes | crates/hboard/tests/c11_web.rs | pass |
| post_records_refuses_foreign_origin | crates/hboard/tests/c11_web.rs | pass |
| real_daemon_port_zero_and_full_coding_task_over_http (now CLI-only setup: hboard token create + hboard file) | crates/hboard/tests/daemon_process.rs | pass |
| codex_mcp_config_is_toml_not_json | crates/hboard/tests/f2_grants.rs | pass |
| crash_matrix | crates/hboard/tests/h1_crash.rs (feature failpoints) | pass |
| sigkill_at_random_times | crates/hboard/tests/h1_crash.rs (feature failpoints, HBOARD_SEED) | pass |
| production_binary_has_no_failpoint_code_path | crates/hboard/tests/h1_nofailpoints.rs | pass |
| claim_exactly_once_under_contention | crates/hboard/tests/b7_concurrency.rs | pass |
| double_approve_one_winner | crates/hboard/tests/b7_concurrency.rs | pass |
| no_busy_errors_reach_clients | crates/hboard/tests/b7_concurrency.rs | pass |
| lease_boundary_pinned | crates/hboard/tests/b6_clock.rs | pass |
| clock_backwards_no_panic | crates/hboard/tests/b6_clock.rs | pass |
| sweeper_idempotent | crates/hboard/tests/b6_clock.rs | pass |
| cron_missed_fires_collapse | crates/hboard/tests/b6_clock.rs | pass |
| cron_month_end_and_leap_day | crates/hboard/tests/b6_clock.rs | pass |
| seeded_invariants | crates/hboard/tests/invariants.rs (HBOARD_SEEDS=200 default, HBOARD_SEED=k, 2000-seed run done once) | pass |
| validator_never_panics_seeded | crates/hboard-core/tests/b2_validator.rs (500 mutations, HBOARD_SEED) | pass |
| validator_errors_name_file_and_path | crates/hboard-core/tests/b2_validator.rs | pass |
| config_error_catalogue | crates/hboard-core/tests/config_errors.rs (32 bad configs, one per code) | pass |
| config_errors_reference_covers_every_code | crates/hboard-core/tests/config_errors.rs | pass |
| export_counts_match_db_and_no_token_hash | crates/hboard/tests/h10_export.rs | pass |
| export_two_runs_identical_except_exported_at | crates/hboard/tests/h10_export.rs | pass |
| export_since_filters_events_only | crates/hboard/tests/h10_export.rs | pass |
| export_cli_real_binary | crates/hboard/tests/h10_export.rs | pass |
| backup_while_writer_commits_passes_integrity | crates/hboard/tests/h6_backup.rs | pass |
| backup_restore_round_trip_export_identical | crates/hboard/tests/h6_backup.rs | pass |
| restore_refuses_running_daemon_and_newer_schema | crates/hboard/tests/h6_backup.rs + crates/hboard-sqlite/tests/h6_restore_schema.rs | pass |
| backup_restore_cli_real_binary | crates/hboard/tests/h6_backup.rs | pass |
| doctor_clean_project_has_no_failures | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_bad_daemon_yaml_fails | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_non_loopback_listen_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_ui_secret_mode_fails | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_missing_ui_secret_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_db_mode_fails | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_invalid_project_config_fails | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_stale_lease_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_hold_warns_with_reason | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_long_pending_approval_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_missing_trunk_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_not_a_git_repo_warns | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_unknown_project_fails | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_binary_clean_exit_0 | crates/hboard/tests/h7_doctor.rs (spawned binary) | pass |
| doctor_binary_json_and_bad_yaml_exit_2 | crates/hboard/tests/h7_doctor.rs (spawned binary) | pass |
| epoch_of_known_values / exit_code_rules | crates/hboard/src/doctor.rs unit tests | pass |
| status_json_shape | crates/hboard/tests/b5_status.rs (real daemon, port 0) | pass |
| status_counts_match_board | crates/hboard/tests/b5_status.rs (real daemon + CLI token/file) | pass |
| status_unreachable_exit_2 | crates/hboard/tests/b5_status.rs (spawned binary) | pass |
| parse_epoch_known_values | crates/hboard/src/doctor.rs unit test (round trip via format_epoch) | pass |
| security_headers_on_every_page | crates/hboard/tests/h8_web.rs | pass |
| script_fixture_renders_escaped_on_every_page | crates/hboard/tests/h8_web.rs | pass |
| post_without_cookie_refused | crates/hboard/tests/h8_web.rs | pass |
| post_wrong_origin_refused | crates/hboard/tests/h8_web.rs | pass |
| decide_changed_hash_refused | crates/hboard/tests/h8_web.rs | pass |
| skills_mark_agent_text_untrusted | crates/hboard/tests/h8_web.rs | pass |
| version_output_matches_format_and_schema | crates/hboard/tests/h11_version.rs (spawned binary) | pass |
| version_string_const_matches_binary | crates/hboard/tests/h11_version.rs | pass |
| mcp_version_output_matches_format | crates/hboard-mcp/tests/version.rs (spawned hboard-mcp) | pass |
| revoked_token_rejected_next_call_and_lease_not_freed | crates/hboard/tests/b8_tokens.rs (real daemon) | pass |
| rotated_old_token_rejected_new_accepted | crates/hboard/tests/b8_tokens.rs (real daemon) | pass |
| grants_list_never_prints_secret | crates/hboard/tests/b8_tokens.rs (spawned binary) | pass |
| reject_can_cite_a_rule_id | crates/hboard/tests/m5.rs | pass |
| failing_sentinel_files_exactly_one_open_item | crates/hboard/tests/m5.rs | pass |
| judgement_fact_only_from_holder_or_coordinator | crates/hboard/tests/m5.rs | pass |
| after_blocks_until_predecessor_done | crates/hboard/tests/n2_after.rs | pass |
| after_unknown_id_refused | crates/hboard/tests/n2_after.rs | pass |
| after_cycle_refused | crates/hboard/tests/n2_after.rs | pass |
| file_items_after_by_index | crates/hboard/tests/n2_after.rs | pass |
| failed_predecessor_holds_successor | crates/hboard/tests/n2_after.rs | pass |
| third_step_waits_until_a_resource_is_free | crates/hboard/tests/n4_resources.rs | pass |
| resource_released_on_submit | crates/hboard/tests/n4_resources.rs | pass |
| resource_released_on_expiry | crates/hboard/tests/n4_resources.rs | pass |
| all_or_nothing_acquisition | crates/hboard/tests/n4_resources.rs | pass |
| holder_reclaim_of_a_newer_step_leaves_the_oldest_waiter | crates/hboard/tests/n4_resources.rs | pass |
| two_and_three_waiters_are_served_oldest_first | crates/hboard/tests/n4_resources.rs | pass |
| unclaimable_waiter_does_not_block_past_its_reservation | crates/hboard/tests/n4_resources.rs | pass |
| unknown_resource_refused_by_validator | crates/hboard/tests/n4_resources.rs | pass |
| v3_database_upgrades_to_resource_leases | crates/hboard-sqlite/tests/migrations.rs | pass |
| app_serves_dir_bundle_with_content_types | crates/hboard/tests/s1_app.rs | pass |
| app_traversal_and_encoded_paths_are_404 | crates/hboard/tests/s1_app.rs (raw TCP) | pass |
| app_dir_edit_seen_between_requests | crates/hboard/tests/s1_app.rs | pass |
| app_dir_symlink_out_is_404 | crates/hboard/tests/s1_app.rs | pass |
| app_headers_cache_rules_and_login_page_unchanged | crates/hboard/tests/s1_app.rs | pass |
| app_redirect_methods_fallback_404 | crates/hboard/tests/s1_app.rs | pass |
| embedded_bundle_served_and_status_reports_app | crates/hboard/tests/s1_app.rs | pass |
| app_dir_missing_index_refuses_start_before_binding | crates/hboard/tests/s1_app.rs (spawned binary) | pass |
| app_dir_override_serves_built_bundle_and_reports_status | crates/hboard/tests/s1_app.rs (spawned binary) | pass |
| no_cargo_manifest_dir_in_hboard_src | crates/hboard/tests/s2_up.rs | pass |
| resolve_url_order_priority | crates/hboard/tests/s2_up.rs | pass |
| url_answers_checks_tcp | crates/hboard/tests/s2_up.rs | pass |
| up_on_empty_home_starts_daemon_and_status_answers | crates/hboard/tests/s2_up.rs (spawned binary) | pass |
| second_up_attaches_and_after_kill9_starts_new | crates/hboard/tests/s2_up.rs (spawned binary) | pass |
| up_exit_3_on_foreign_listener | crates/hboard/tests/s2_up.rs (spawned binary) | pass |
| up_exit_1_on_corrupt_daemon_yaml | crates/hboard/tests/s2_up.rs (spawned binary) | pass |
| up_foreground_prints_url_and_exits_zero_on_sigterm | crates/hboard/tests/s2_up.rs (spawned binary) | pass |
| init_from_installed_binary_in_empty_dir | crates/hboard/tests/s2_up.rs (copied binary) | pass |
| owner_routes_gate_credentials | crates/hboard/tests/s3_enroll.rs | pass |
| owner_token_lifecycle_and_list_never_leaks_secret | crates/hboard/tests/s3_enroll.rs | pass |
| token_cli_uses_daemon_when_running_and_direct_flag_shows_direct_db | crates/hboard/tests/s3_enroll.rs (spawned daemon) | pass |
| enroll_flow_exit_codes_files_env_block_and_json | crates/hboard/tests/s3_enroll.rs (spawned daemon) | pass |
| enroll_without_daemon_exits_2 | crates/hboard/tests/s3_enroll.rs (spawned binary) | pass |
| enrolled_token_passes_shim_probe | crates/hboard/tests/s3_enroll.rs (daemon + `hboard mcp`) | pass |
| autostart_starts_daemon_and_second_shim_attaches | crates/hboard/tests/s3_enroll.rs (spawned daemon via shim) | pass |
| without_autostart_variable_the_failure_is_todays | crates/hboard/tests/s3_enroll.rs (spawned binary) | pass |
| url_host_port_parses_hosts | crates/hboard-mcp/tests/autostart.rs | pass |
| loopback_hosts_are_exactly_the_three | crates/hboard-mcp/tests/autostart.rs | pass |
| autostart_allowed_needs_loopback_url_and_daemon_yaml | crates/hboard-mcp/tests/autostart.rs | pass |
| v4_database_upgrades_to_agent_created_revoked | crates/hboard-sqlite/tests/migrations.rs | pass |
| peer_allowed_boundaries | crates/hboard/tests/s4_peer.rs | pass |
| check_listen_rule | crates/hboard/tests/s4_peer.rs | pass |
| no_ui_authed_call_passes_none | crates/hboard/tests/s4_peer.rs (source grep) | pass |
| route_table_from_loopback_passes_and_gates_credentials | crates/hboard/tests/s4_peer.rs | pass |
| route_table_from_refused_peers_gets_403_source_not_allowed | crates/hboard/tests/s4_peer.rs (forged peer 8.8.8.8/192.168.1.5/::ffff:10.0.0.1) | pass |
| route_table_from_tailnet_peers_passes | crates/hboard/tests/s4_peer.rs (forged peer) | pass |
| ui_cookie_on_v1_call_is_wrong_credential_from_any_peer | crates/hboard/tests/s4_peer.rs | pass |
| origin_check_accepts_own_addr_and_public_url_host_only | crates/hboard/tests/s4_peer.rs | pass |
| secure_cookie_only_with_https_public_url | crates/hboard/tests/s4_peer.rs | pass |
| five_bad_logins_then_429_then_window_resets_and_success_resets | crates/hboard/tests/s4_peer.rs (injected clock) | pass |
| login_limiter_table_is_bounded_at_1024 | crates/hboard/tests/s4_peer.rs | pass |
| daemon_refuses_wildcard_listen_before_binding | crates/hboard/tests/s4_peer.rs (spawned binary) | pass |
| public_url_shape_is_validated | crates/hboard-core/tests/config_errors.rs | pass |
| pair_code_valid_299s_refused_at_301 | crates/hboard/tests/s5_pair.rs (injected clock) | pass |
| pair_get_page_never_consumes_the_code | crates/hboard/tests/s5_pair.rs | pass |
| pair_concurrent_posts_exactly_one_winner | crates/hboard/tests/s5_pair.rs (20 concurrent) | pass |
| pair_bad_codes_hit_the_limiter_429 | crates/hboard/tests/s5_pair.rs | pass |
| pair_post_rejects_role_token_and_foreign_origin | crates/hboard/tests/s5_pair.rs | pass |
| device_token_works_as_cookie_and_bearer_on_owner_routes | crates/hboard/tests/s5_pair.rs | pass |
| revoked_device_refused_on_next_call_cookie_and_bearer | crates/hboard/tests/s5_pair.rs | pass |
| idle_expired_device_refused | crates/hboard/tests/s5_pair.rs (injected clock) | pass |
| login_mints_device_cookie_never_the_file_secret | crates/hboard/tests/s5_pair.rs | pass |
| file_secret_from_tailnet_peer_gets_pair_required_not_a_session | crates/hboard/tests/s5_pair.rs (forged peer) | pass |
| loopback_peer_any_127_address_can_log_in | crates/hboard/tests/s5_pair.rs (forged peer) | pass |
| owner_list_devices_never_exposes_hash_or_token | crates/hboard/tests/s5_pair.rs | pass |
| new_owner_routes_require_owner_credential_and_peer | crates/hboard/tests/s5_pair.rs | pass |
| devices_db_file_holds_only_hashes_and_is_mode_600 | crates/hboard/tests/s5_pair.rs (file-backed store) | pass |
| real_daemon_creates_devices_db_0600 | crates/hboard/tests/s5_pair.rs (spawned binary) | pass |
| cli_pair_qr_sends_link_to_qrencode_stdin_not_argv_and_devices_roundtrip | crates/hboard/tests/s5_pair.rs (real daemon + fake qrencode) | pass |
| device_idle_days_is_validated | crates/hboard-core/tests/config_errors.rs | pass |
| devices_schema (fresh v1 + 0600, legacy upgrade, newer refused, pair-code atomicity) | crates/hboard-sqlite/tests/devices_schema.rs | pass |
| logs_never_contain_secrets (S5 pair-code/device-token/query-string canaries) | crates/hboard/tests/h5_logging.rs | pass |
| pair_form_post_redirects_to_app_and_json_stays_token_once | crates/hboard/tests/s5_pair.rs (303 Location /app/ + cookie; JSON unchanged) | pass |
| display_url_rules | crates/hboard/tests/s2_up.rs (unit) | pass |
| up_wildcard_listen_starts_and_attaches_without_printing_wildcard_url | crates/hboard/tests/s2_up.rs (real process, plain startup and JSON attach) | pass |
| foreground_wildcard_json_stdout_contains_only_the_status | crates/hboard/tests/s2_up.rs (real process, --foreground --json) | pass |
| up_wildcard_listen_with_public_url_prints_public_url | crates/hboard/tests/s2_up.rs (real process, --json) | pass |
| doctor_wildcard_listen_without_public_url_warns | crates/hboard/tests/h7_doctor.rs | pass |
| g1_approval_expands_step_and_record_missing_association_absent (follow-up b: nested step/record are slim, exactly the documented keys; fields_json/links_json/hold_json never travel) | crates/hboard/tests/w3_ui_fields.rs | pass |
| g2_approval_created_at_stored_on_row_absent_for_older_rows (was: from_event; follow-up a stores it on the row, migration 6) | crates/hboard/tests/w3_ui_fields.rs | pass |
| g3_record_hold_expands_record_team_and_ghost_holds_do_not (follow-up b: slim record) | crates/hboard/tests/w3_ui_fields.rs | pass |
| g4_record_detail_includes_steps_in_run_flow_order | crates/hboard/tests/w3_ui_fields.rs (+ Store::list_steps_for_record) | pass |
| g5_board_pagination_stable_order_cursors_and_rejections | crates/hboard/tests/w3_ui_fields.rs | pass |
| board_cursor_round_trips_for_hyphenated_project | crates/hboard/tests/w3_ui_fields.rs | pass |
| g5_events_pagination_since_exclusive_and_cursors | crates/hboard/tests/w3_ui_fields.rs | pass |
| v5_database_upgrades_to_approval_created_at | crates/hboard-sqlite/tests/migrations.rs | pass |
| w4_1_wildcard_listen_accepts_loopback_names_on_same_port | crates/hboard/tests/w4_wildcard.rs (in-process) | pass |
| w4_1_non_wildcard_listen_does_not_gain_loopback_alias | crates/hboard/tests/w4_wildcard.rs (control) | pass |
| w4_1_real_wildcard_daemon_loopback_pair_login_and_refusals | crates/hboard/tests/w4_wildcard.rs (real process: pair CLI, login, evil Origin/Host) | pass |
| w4_1_real_non_loopback_peer_gets_source_not_allowed | crates/hboard/tests/w4_wildcard.rs (real process, LAN source) | pass |
| w4_2_v5_database_gets_consistent_pre_v5_backup_and_migrates | crates/hboard-sqlite/tests/migrations.rs | pass |
| w4_2_existing_backup_is_skipped_not_overwritten | crates/hboard-sqlite/tests/migrations.rs | pass |
| w4_2_fresh_database_makes_no_backup | crates/hboard-sqlite/tests/migrations.rs | pass |
| backup_file_created_before_migrating_non_empty_db (W4-2 semantics: source-version name, VACUUM INTO image, 0600, skip on rerun) | crates/hboard-sqlite/src/lib.rs unit | pass |
| doctor_reports_pre_migration_backup_as_info | crates/hboard/tests/h7_doctor.rs | pass |
| e1_solo_day_scenario_a_and_h_real_process | crates/hboard/tests/e2e_solo_day.rs (real daemon process, CLI setup, per-phase counts) | pass |
| e2_concurrent_claims_no_double_lease_seeded | crates/hboard/tests/e2e_concurrency.rs (10 agents x 20 records, seeded shuffle, HBOARD_SEED) | pass |
| e2_kill9_restart_nothing_decided_twice | crates/hboard/tests/e2e_concurrency.rs (real kill -9, restart, double decide) | pass |
| e3_volume_read_routes_p95_under_200ms | crates/hboard/tests/e2e_volume.rs (#[ignore], via scripts/e2e.sh; 10k records / 100k events / 5k approvals / 300 holds, real daemon). DN-91: needs-you parses each created_at once and writes the approval bytes directly. The p95 budget stays 200 ms | pass |
| pending_order_matches_the_value_sort_on_a_random_set | crates/hboard/src/api/server.rs unit (DN-91). Once-parse order matches the old Value sort on a randomised set | pass |
| approval_projection_matches_the_value_bytes | crates/hboard/src/api/server.rs unit (DN-91). Projected approval bytes match the old Value projection | pass |
| hand_written_inbox_matches_serde | crates/hboard/src/api/server.rs unit (DN-91). Hand-written inbox body matches serde, including control characters | pass |
| e4_hostile_input_and_protocol_abuse_no_500_no_hang_no_secret | crates/hboard/tests/e2e_abuse.rs (real daemon, raw TCP probes + hostile content). F-001: one cookie with write shutdown is 401; 100 and 1000 cookie pairs and 200 Cookie headers are 431 headers_too_large with Connection: close; six such login floods leave the next bad login at 401 | pass |
| e5_auth_matrix_route_x_credential_x_peer_x_origin | crates/hboard/tests/e2e_auth_matrix.rs (24 routes x 11 creds x 5 origins x 3 peers, real daemon) | pass |
| e6_pairing_race_200_devices_revoke_race_hostile_label | crates/hboard/tests/e2e_pairing.rs (real daemon: 50-way race, 201 devices, revoke, hostile label) | pass |
| e7_every_historical_version_upgrades_with_one_own_version_backup | crates/hboard-sqlite/tests/migrations.rs (v1..current sweep) | pass |
| e7_downgrade_is_refused_with_a_clear_message | crates/hboard-sqlite/tests/migrations.rs | pass |
| e7_stale_lock_after_kill9_and_second_daemon_and_port_in_use | crates/hboard/tests/e2e_faults.rs (real processes) | pass |
| e7_ten_concurrent_up_exactly_one_daemon | crates/hboard/tests/e2e_faults.rs (10 concurrent up, pgrep count) | pass |
| e8_shim_frames_and_grants_real_daemon | crates/hboard/tests/e2e_shim_cli.rs (real shim process: all tools x 2 roles, malformed/oversized/concurrent frames) | pass |
| e8_cli_misuse_exit_codes_no_daemon | crates/hboard/tests/e2e_shim_cli.rs (dead URL: status/file/pair/devices; doctor offline) | pass |
| e9_config_fuzz_seeded_validate_and_doctor_agree | crates/hboard/tests/e2e_config_fuzz.rs (30 seeded mutations via real binary, HBOARD_SEED) | pass |
| e10_sigterm_under_load_then_restart_consistent | crates/hboard/tests/e2e_time_shutdown.rs (SIGTERM mid-load, exit 0, restart consistent) | pass |
| e10_sigterm_during_start_and_20_start_stop_cycles | crates/hboard/tests/e2e_time_shutdown.rs (SIGTERM at start; 20 cycles all exit 0) | pass |
| kc12_hostile_text_is_data_and_changes_nothing | crates/hboard/tests/kc12_hostile_text.rs (engine + sqlite, no daemon). DN-52: sanitized fields follow DN-2; cited, source, failing_clause and reason_code are raw; backup, restore and export keep the stored bytes; no hold and no decided approval | pass |
| kc12_owner_file_route_and_call_surface | crates/hboard/tests/kc12_hostile_text.rs (in-process POST /v1/records and /v1/call). The file route splits cited on commas. Tool refusals stay HTTP 200 ok:false except too_large. The daemon log does not echo the raw sample | pass |

## Work order 17

| Requirement | Test |
|---|---|
| PL-10 stable content digest and immutable revisions | `fixed_digest_vectors`, `sqlite_content_conformance` |
| PL-11 upgrade and pre-upgrade copy | `v7_content_upgrade_keeps_legacy_data_and_pre_upgrade_copy` |
| PL-11 verify stored bytes on read | `published_body_tampering_is_refused_even_with_original_digest` |
| PL-11 survive adapter outage and retry once due | `committed_approval_survives_adapter_outage_and_publishes_once` |
| PL-11 recover after approval commit | `approval_commit_crash_keeps_pending_publication` (failpoints) |

## Work order 18

| Requirement | Test | Status |
|---|---|---|
| PL-50 named identity roles, third-project rejection, everywhere revocation, duplicate name and second-insert rollback | crates/hboard/tests/c8_projects.rs | pass |
| PL-50 doctor compares memberships across databases without exposing secrets | crates/hboard/tests/h7_doctor.rs | pass |
| PL-50 multi-project token canary across output, logs and database files | crates/hboard/tests/h5_logging.rs | pass |
| PL-51 exact Claude Code and Codex MCP files, credential reuse across selected projects, rejection in a third, and legacy Claude Code output | `enroll_writes_golden_project_configs_and_one_credential_per_harness` in crates/hboard/tests/c8_projects.rs | pass |
| PL-52 stable library error codes, inherited descriptions and legacy role loading | crates/hboard-core/tests/config_errors.rs | pass |

## Work order 13

| Test | File | Status |
|---|---|---|
| stale_daemon_is_reported_on_up_status_and_doctor | crates/hboard/tests/w13_first_run.rs | pass |
| same_binary_is_not_stale_and_restart_keeps_the_database | crates/hboard/tests/w13_first_run.rs | pass |
| restart_refuses_a_non_hboard_listener | crates/hboard/tests/w13_first_run.rs | pass |
| stop_is_a_noop_when_nothing_is_listening | crates/hboard/tests/w13_first_run.rs | pass |
| daemon_home_is_refused | crates/hboard/tests/w13_first_run.rs | pass |
| fresh_directory_inits_and_validates | crates/hboard/tests/w13_first_run.rs | pass |
| empty_roles_names_the_file | crates/hboard/tests/w13_first_run.rs | pass |
| daemon_check_names_projects_and_an_empty_list | crates/hboard/tests/w13_first_run.rs | pass |
| enroll_prints_bash_and_fish_and_launch_hides_the_token | crates/hboard/tests/w13_first_run.rs | pass |
| reverse_harness_pairing_accepted_and_same_family_refused | crates/hboard/tests/w13_first_run.rs | pass |

## Work order 19

| Requirement | Test | Status |
|---|---|---|
| PL-12 missing content section uses sqlite | crates/hboard-core/tests/routing_config.rs `missing_content_section_uses_sqlite` | pass |
| PL-12 E-CFG-050 unknown adapter | `unknown_adapter_name` | pass |
| PL-12 E-CFG-051 capability refusal | `capability_refusal` | pass |
| PL-12 E-CFG-052 engine without transactions | `engine_adapter_without_transactions` | pass |
| PL-12 E-CFG-053 credential in the file, env name allowed | `credential_written_in_the_file`, `environment_variable_name_is_allowed` | pass |
| PL-12 E-CFG-054 unknown content kind | `content_group_names_an_unknown_kind` | pass |
| PL-12 E-CFG-055 type not built | `adapter_type_is_not_built` | pass |
| PL-12: CONFIG_ERRORS.md covers every stable Rust source error code; every documented E-CFG code exists in Rust sources, which contain at least 30 distinct E-CFG codes | crates/hboard-core/tests/config_errors.rs `config_errors_reference_covers_every_code` | pass |
| PL-13 outside edit drifts and canon excludes it | crates/hboard/tests/pl13_drift.rs `outside_edit_drifts_and_canon_excludes_it` | pass |
| PL-13 adopt leaves approved content | `adopt_proposes_the_outside_text_and_leaves_approved_content` | pass |
| PL-13 overwrite republishes and clears the flag | `overwrite_republishes_the_approved_revision_and_clears_the_flag` | pass |
| PL-13 no detection means no drift | `adapter_without_edit_detection_never_marks_drift` | pass |
| PL-13 outbox publishes once after drift | `outbox_publishes_once_after_drift_handling` | pass |
| PL-14 restore and doctor integrity | crates/hboard/tests/pl14_mirror.rs `snapshot_restores_and_doctor_has_no_integrity_failure` | pass |
| PL-14 flipped byte refused | `flipped_byte_is_refused` | pass |
| PL-14 restore refuses a live database | `restore_refuses_a_database_a_daemon_holds` | pass |
| PL-14 retention with an injected clock | `retention_keeps_newest_verified_and_the_budget` and `mirror::tests::retention_keeps_newest_verified_and_the_budget` | pass |
| PL-14 failing command recorded, dir still succeeds, no shell | `failing_command_is_recorded_and_dir_still_succeeds` | pass |
| PL-14 snapshot while a writer runs | `snapshot_during_writes_verifies` | pass |
| PL-14 tail plus snapshot matches live counts | `tail_plus_snapshot_matches_live_counts` | pass |
| PL-14 devices and tokens opt-in, ui-secret absent | `devices_and_tokens_are_opt_in_and_the_ui_secret_is_absent` | pass |
| PL-15 doctor age warning and adapter capabilities | `doctor_warns_when_the_verified_set_is_old_and_lists_adapter_capabilities` | pass |
| PL-14 mirror and restore CLI parse | `mirror_commands_parse` | pass |
| PL-14 ISO week and stale schedule | `mirror::tests::iso_week_of_2024_01_01_is_week_1`, `daily_schedule_is_stale_after_two_intervals` | pass |

## Work order 22

| Test | File | Status |
|---|---|---|
| peek_matches_claim_next_and_writes_nothing | crates/hboard/tests/wo22_work_loop.rs | pass |
| shipped_roles_keep_loop_defaults_and_skills_share_one_text | crates/hboard/tests/wo22_work_loop.rs | pass |
| wait_for_work_wakes_caps_and_keeps_the_session | crates/hboard/tests/wo22_work_loop.rs | pass |
| hook_decision_table_against_a_real_daemon | crates/hboard/tests/wo22_work_loop.rs | pass |
| two_sessions_on_one_token_stay_separate_and_fail_open | crates/hboard/tests/wo22_work_loop.rs | pass |
| wait_for_work_returns_when_the_daemon_shuts_down | crates/hboard/tests/wo22_work_loop.rs | pass |
| work_loop_settings_are_checked | crates/hboard-core/tests/config_errors.rs | pass |
| session_loops_upgrade_from_schema_9_and_reopen | crates/hboard-sqlite/tests/migrations.rs | pass |
| decision core unit tests | crates/hboard-core/src/engine/work_loop.rs | pass |

## Work order 20

| Test | File | Status |
|---|---|---|
| kinds_accept_valid_revisions_and_refuse_bad_fields | crates/hboard/tests/pl20_pm.rs | pass |
| links_refuse_each_violation_and_keep_legacy_phase_ids | crates/hboard/tests/pl20_pm.rs | pass |
| guards_refuse_and_accept | crates/hboard/tests/pl20_pm.rs | pass |
| dependency_cycles_cover_a_diamond_and_a_10000_node_chain | crates/hboard/tests/pl20_pm.rs | pass |
| pm_roles_keep_independence_for_roadmapper_and_releaser | crates/hboard/tests/pl20_pm.rs | pass |
| release_prepare_refuses_unfinished_work_and_release_run_files | crates/hboard/tests/pl20_pm.rs | pass |
| owner_proposal_leaves_the_approved_revision_unchanged_while_pending | crates/hboard/tests/pl20_pm.rs | pass |
| approved_revision_bytes_are_immutable | crates/hboard/tests/pl20_pm.rs | pass |
| epic_is_done_only_by_its_tasks_and_decomposition_files_them | crates/hboard/tests/pl20_pm.rs | pass |
| adapter_outage_keeps_the_approval_and_publishes_once | crates/hboard/tests/pl20_pm.rs | pass |
| doctor_warns_when_pm_kinds_have_no_drafter | crates/hboard/tests/pl20_pm.rs | pass |
| roadmap_and_releases_reads_follow_the_board | crates/hboard/tests/pl20_pm.rs | pass |
| I13 every ships_in target exists; I14 approved revision matches the pointer | crates/hboard/tests/invariants.rs | pass |

## Work order 21

| Requirement | Test | Status |
|---|---|---|
| PL-30 each product kind round-trips and a missing field is schema_invalid | `each_kind_round_trips_and_a_gap_is_refused` in crates/hboard/tests/d1_product.rs, plus `each_kind_accepts_a_complete_revision_and_refuses_a_gap` | pass |
| PL-30 approving a successor supersedes the old decision in one transaction | `approving_a_successor_supersedes_the_old_decision` | pass |
| PL-30 a crash between the pointer write and the supersede write leaves no half state | `decision_supersede_crash_rolls_back` (failpoints) | pass |
| PL-30 planner decisions still load | `legacy_planner_decisions_still_load` and `legacy_decision_maps_and_loads` | pass |
| PL-31 each new guard accepts and refuses | `guards_refuse_and_a_bad_submit_does_not_publish`, `contrast_pair_refuses_undefined_role_and_low_ratio`, `dark_set_must_match_light_roles`, `orphan_citation_fails_and_known_citation_passes`, `wcag_vectors_and_boundary` | pass |
| PL-31 product trio independence for strategist and designer | `product_trio_is_independent_for_strategist_and_designer` | pass |
| PL-31 a builder token cannot write a product kind, on the route and on the tool | `builder_cannot_write_a_product_kind` and `owner_routes_and_the_builder_call_refuse_product_writes` | pass |
| PL-33 owner edit enters after draft and the approved revision stays while pending | `owner_edit_keeps_the_approved_revision_while_pending` | pass |
| PL-34 export is deterministic and a pending revision is never exported | `export_is_deterministic_and_a_pending_design_is_not_exported` and `exports_are_deterministic` | pass |
| PL-34 adapter outage at approval, then one publish | `approval_stands_when_the_adapter_is_down_and_publishes_once` | pass |
| A project with no product documents is unchanged | `a_project_without_product_documents_is_unchanged` | pass |

## N3 questions

Workspace count below is `cargo test --workspace` from scripts/verify.sh: 496 passed. VERIFY OK 924 is that count plus the failpoint pass (428). `ask_mid` ran inside that failpoint pass.

| Test | File | Status |
|---|---|---|
| ask_reaches_coordinator_first | crates/hboard/tests/n3_questions.rs | pass |
| pass_up_reaches_person_inbox | crates/hboard/tests/n3_questions.rs | pass |
| ask_without_coordinator_goes_to_person | crates/hboard/tests/n3_questions.rs | pass |
| answer_visible_in_read_item | crates/hboard/tests/n3_questions.rs | pass |
| non_coordinator_cannot_answer | crates/hboard/tests/n3_questions.rs | pass |
| person_answer_requires_cookie | crates/hboard/tests/n3_questions.rs | pass |
| question_calls_are_idempotent | crates/hboard/tests/n3_questions.rs | pass |
| person_answer_replay_returns_the_first_answer | crates/hboard/tests/n3_questions.rs | pass |
| question_and_answer_byte_limits | crates/hboard/tests/n3_questions.rs | pass |
| pass_up_note_is_limited | crates/hboard/tests/n3_questions.rs | pass |
| unanswered_cap_counts_open_and_passed | crates/hboard/tests/n3_questions.rs | pass |
| non_holder_cannot_ask | crates/hboard/tests/n3_questions.rs | pass |
| submit_and_approval_and_reopen_withdraw_questions | crates/hboard/tests/n3_questions.rs | pass |
| inactivity_does_not_sweep_open_or_passed_questions | crates/hboard/tests/n3_questions.rs | pass |
| lease_expiry_still_sweeps_and_withdraws_questions | crates/hboard/tests/n3_questions.rs | pass |
| answered_and_withdrawn_question_invariant | crates/hboard/tests/n3_questions.rs | pass |
| questions_cli_lists_and_answers | crates/hboard/tests/n3_questions.rs | pass |
| questions_cli_daemon_down_exits_2 | crates/hboard/tests/n3_questions.rs | pass |
| schema_9_database_keeps_its_row_and_writes_pre_v9_backup | crates/hboard-sqlite/tests/migrations.rs | pass |
| ask_mid inside crash_matrix | crates/hboard/tests/h1_crash.rs (feature failpoints) | pass |

## N7 packaging

Workspace count for this tree is `cargo test --workspace` from `scripts/verify.sh`: 519 passed. VERIFY OK 970 is that count plus the failpoint pass (451). The N3 rows above stay the 018c01e run (496 and 924). The Linux systemd runtime was not started. `systemd_unit_lints_when_systemd_analyze_exists` returns without a lint when systemd-analyze is absent. `launchd_restarts_the_daemon_it_started` ran on this Mac: doctor exited 0, and launchd started a new pid after the first one stopped.

| Test | File | Status |
|---|---|---|
| inner_checksum_mismatch_refuses | crates/hboard/tests/n7_packaging.rs | pass |
| outer_checksum_mismatch_refuses_before_extract | crates/hboard/tests/n7_packaging.rs | pass |
| install_is_idempotent | crates/hboard/tests/n7_packaging.rs | pass |
| force_backs_up_the_unit_and_leaves_daemon_yaml | crates/hboard/tests/n7_packaging.rs | pass |
| placeholder_status_is_rejected | crates/hboard/tests/n7_packaging.rs | pass |
| dist_status_is_accepted | crates/hboard/tests/n7_packaging.rs | pass |
| daemon_home_project_dir_is_refused | crates/hboard/tests/n7_packaging.rs | pass |
| odd_prefix_is_refused | crates/hboard/tests/n7_packaging.rs | pass |
| root_is_refused | crates/hboard/tests/n7_packaging.rs | pass |
| rendered_unit_mentions_the_project_and_lints | crates/hboard/tests/n7_packaging.rs | pass |
| unit_templates_carry_no_secret | crates/hboard/tests/n7_packaging.rs | pass |
| systemd_unit_lints_when_systemd_analyze_exists | crates/hboard/tests/n7_packaging.rs | pass |
| artifact_name_uses_the_package_version_and_host | crates/hboard/tests/n7_packaging.rs | pass |
| fish_install_prints_shell_fish | crates/hboard/tests/n7_packaging.rs | pass |
| archive_layout_installs_from_its_own_script | crates/hboard/tests/n7_packaging.rs | pass |
| uninstall_keeps_daemon_yaml_and_removes_the_binary | crates/hboard/tests/n7_packaging.rs | pass |
| uninstall_keeps_the_binary_when_status_succeeds | crates/hboard/tests/n7_packaging.rs | pass |
| prove_binary_matches_embedded_source | crates/hboard/tests/n7_packaging.rs | pass |
| a_running_daemon_is_left_running | crates/hboard/tests/n7_packaging.rs | pass |
| launchd_restarts_the_daemon_it_started | crates/hboard/tests/n7_packaging.rs | pass |

## WO-34 daemon maintenance

| Acceptance tests | Suite | Result |
|---|---|---|
| `restart_uses_launchctl_when_supervised`, `restart_uses_systemctl_when_supervised`, `restart_unsupervised_is_unchanged`, `stop_under_supervisor_never_lies` | crates/hboard/tests/w13_first_run.rs | pass |
| `backup_all_writes_every_project_and_a_manifest`, `backup_all_modes_are_700_and_600`, `backup_single_project_unchanged`, `backup_never_migrates` | crates/hboard/tests/h6_backup.rs | pass |
| `rebuild_refuses_root`, `rebuild_stops_without_the_pinned_bun_and_prints_the_fix`, `rebuild_skips_ui_when_inputs_are_unchanged` | crates/hboard/tests/wo34_rebuild.rs | pass |
| `rebuild_backs_up_before_the_swap`, `rebuild_swaps_by_rename_and_keeps_prev`, `rebuild_checks_the_binary_embeds_the_real_ui` | crates/hboard/tests/wo34_rebuild.rs | pass |
| `rebuild_dry_run_changes_nothing`, `rebuild_sandbox_never_touches_the_real_home`, `rebuild_rollback_restores_prev`, `rebuild_keeps_only_five_backup_sets`, `rebuild_fish_twin_runs_the_same_script` | crates/hboard/tests/wo34_rebuild.rs | pass |

## Work-loop enrollment and inbox (WO-25)

| Check | Test | Expected |
|---|---|---|
| Both harnesses and project counts, credential canary, repeated enroll and custom hook preservation | `enroll_writes_golden_project_configs_and_one_credential_per_harness` | Exact generated bytes and one registration per event |
| One-word launch lines | `crates/hboard/tests/w13_first_run.rs` | Claude Code and Codex launch lines both end in `go` |
| Inbox append order | `crates/hboard/src/api/server.rs` | Original fields serialize in their existing order, with an empty `stuck_sessions` appended |
| No progress, lease release, inactive session, other stops, hostile title, and authorization | `hook_decision_table_against_a_real_daemon` | One bounded item, removed on release or inactivity, and HTTP 403 for a role bearer |

## Organization documents (WO-24)

| Test | Location | Result |
|---|---|---|
| inheritance_configuration_reports_each_invalid_rule | crates/hboard/tests/c3_config.rs | pass |
| inherited_persona_freezes_and_survives_without_its_source | crates/hboard/tests/d1_product.rs | pass |
| approved_override_is_local_to_its_consuming_project | crates/hboard/tests/d1_product.rs | pass |
| inherited_drift_is_excluded_without_observing_the_adapter | crates/hboard/tests/pl13_drift.rs | pass |
| doctor_warns_about_missing_inherited_source | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_warns_above_canon_snapshot_byte_limit | crates/hboard/tests/h7_doctor.rs | pass |
| owner_views_project_health_and_redact_credentials | crates/hboard/tests/owner_info.rs | pass |

## Inbox read errors and hook PATH (WO-31)

| Test | Location | Result |
|---|---|---|
| stuck_session_read_error_is_null_not_an_empty_list (failpoint `stuck_sessions_read`) | crates/hboard/tests/wo31_store_errors.rs | pass |
| stuck_session_read_without_failure_keeps_empty_list_bytes | crates/hboard/tests/wo31_store_errors.rs | pass |
| hand_written_inbox_matches_serde (null case added) | crates/hboard/src/api/server.rs | pass |
| doctor_hook_path_resolves_to_the_running_binary | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_hook_path_warns_when_hboard_is_not_found | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_hook_path_warns_when_hboard_resolves_elsewhere | crates/hboard/tests/h7_doctor.rs | pass |
| doctor_hook_path_is_silent_without_enrolled_hooks | crates/hboard/tests/h7_doctor.rs | pass |
| has_loop_hooks_matches_the_written_scope_only | crates/hboard/src/grants.rs | pass |

## Harness check after enroll (WO-32)

| Test | Location | Result |
|---|---|---|
| enrolled_claude_code_and_codex_have_no_harness_warning | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| settings_without_hooks_compare_without_hooks | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| changed_permission_grant_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| changed_project_binding_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| wrong_hook_command_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| duplicated_hook_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| hook_on_wrong_event_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| wrong_codex_hook_command_still_warns | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| user_codex_hook_added_after_enroll_is_not_a_warning | crates/hboard/tests/wo32_harness_hooks.rs | pass |
| doctor_hook_path_resolves_to_the_running_binary (no longer tolerates the settings warning) | crates/hboard/tests/h7_doctor.rs | pass |

## Planning proposals and proposed documents (WO-27)

| Test | File | Result |
|---|---|---|
| pm_diff_binds_to_the_proposed_revision | crates/hboard/tests/wo27_proposals.rs | pass |
| pm_diff_for_new_item_is_against_empty | crates/hboard/tests/wo27_proposals.rs | pass |
| pm_diff_absent_for_other_approvals | crates/hboard/tests/wo27_proposals.rs | pass |
| pm_diff_is_bounded | crates/hboard/tests/wo27_proposals.rs | pass |
| initial_release_workflow_reaches_final_gate_from_owner_draft | crates/hboard/tests/wo27_proposals.rs | pass |
| init_writes_release_initial_workflow | crates/hboard/tests/wo27_proposals.rs | pass |
| proposed_present_only_when_pending_or_drifted | crates/hboard/tests/d1_product.rs | pass (pending and current only) |
| every_recipe_names_its_source_and_read_date | crates/hboard/tests/wo22_work_loop.rs | pass |
| field_loop_scripts_parse | crates/hboard/tests/wo29_field_loop.rs | pass |
| dry_run_prints_the_checklist_and_writes_nothing | crates/hboard/tests/wo29_field_loop.rs | pass |
| recorded_run_writes_only_the_chosen_file_and_never_overwrites | crates/hboard/tests/wo29_field_loop.rs | pass |
| N5 proof, conflicts, holds, SHA refusals, racing leases, timeout and replay | crates/hboard/tests/wo30_landing.rs | Real temporary Git repositories |
| N5 HTTP proof on a configured non-default trunk | landing_proof_round_trip_through_real_daemon | Real daemon process and Git repository |
| N5 atomic landing rollback and retry | crates/hboard/tests/c2_atomic.rs | Injected store write failures with real Git proof |
| N5 MCP schema and skill copies | scripts/probe-shim.sh, scripts/probe-shim.fish, shipped_roles_keep_loop_defaults_and_skills_share_one_text | Experimental schema, mirrored instructions |

## WO-33 and WO-26

| Check | Test | Evidence |
|---|---|---|
| Owner record states and role visibility | owner_record_shows_questions_in_every_state, open_question_is_not_in_a_role_view | All four states on owner record. Role reads omit open questions and other roles' questions. |
| Note cleaning, note limit and wire bytes | pass_up_note_is_stored_cleaned_and_shown, pass_up_note_over_two_kib_is_refused, pass_up_reaches_person_inbox | Literal markup survives cleaning, oversized input is refused, and the inbox envelope order is pinned |
| Replay and withdrawn answers | same_text_replay_is_200, withdrawn_question_still_refuses, person_answer_replay_returns_the_first_answer | Existing HTTP contract retained |
| Question metadata migration | asked_by_role_survives_the_session | SQLite v12 fixture, backfill, pre-upgrade backup and removed session |
| Question lifecycle | questions_cli_lists_and_answers | Real daemon ask, pass with note, owner answer, and role and owner readback |
| Aggregate union, failure and single project | all_equals_union_of_per_project, one_failing_project_does_not_fail_the_rest, single_project_daemon_returns_one_slot | Exact project projections plus routing keys, corrupt source and configured order |
| Aggregate authorization and routing | role_bearer_gets_403, aggregate_does_not_expose_credentials, acting_uses_the_items_own_project | Owner guard, canary scan, wrong-project refusal and fresh removal after approval |
| Aggregate cost and full daemon probe | five_project_inbox_cost_is_bounded, real_daemon_three_projects_every_kind | 1,500 items under three seconds and a real three-project union |
| PL-81 session adapter parsing, wire order and storage naming | `session_adapter_round_trips`, `joined_sessions_expose_attach_in_wire_order` | Typed rejection, string serde, two joined harnesses and settings collision guard |
| PL-91 OpenCode admission, warmup, idle stop and RSS | `on_demand_warmup_and_idle_stop_release_capacity` | No launch without an offer; config before MCP; unchanged offer retries without consuming quota; idle stop aborts and releases a slot; RSS is rate-limited; canary absent from fixture files |
| PL-91 OpenCode human wait | `human_wait_keeps_server_past_idle_deadline` | Injected time crosses the idle deadline without stopping or aborting the live session |
| PL-45 ACP frames, scripted turn, cancel, timeout | `bounded_frames`, `scripted_turn_denies_permission_and_reaps`, `cancel_ends_the_turn_locally`, `unanswered_initialize_times_out` | Fixture only; no real agent |
| PL-45 ACP process group | `stop_reaps_the_grandchild` | Scripted child and grandchild; no real agent |
| PL-45 ACP MCP env file | `session_new_keeps_the_canary_out_of_acp_and_removes_the_file` | Canary counted, not printed; file mode 0600 |
| PL-45 ACP environment allowlist | `unlisted_variables_do_not_reach_the_child` | Default and a PATH-only list |
| PL-45 ACP context usage | `usage_updates_measure_context_without_accumulating` | Latest `used`, not a sum |
| PL-45 ACP doctor dry run | `acp_doctor_dry_run_reports_version` | Fixture `initialize`, credential file, allowlist |
| PL-45 Agents ACP label | `app/scripts/agents.test.ts`, `check-agent-runner.ts` | Protocol label `1.0.0`; no server state |

## WO-35

| Test | File | Evidence |
|---|---|---|
| proposed_reports_drifted_when_the_base_moved | crates/hboard/tests/d1_product.rs | HTTP document response preserves the captured proposal when the published digest drifts |
| pm_diff_read_error_today_returns_no_diff | crates/hboard/tests/wo27_proposals.rs | A healthy read returns a diff; a forced SQLite read error returns `None` |

## Interface change gate (DN-368)

| Check | Command | When |
|---|---|---|
| UI build, contracts, script tests, and browser checks | `bash app/scripts/ui-verify.sh` | Changes touching `app/`; immediately before `b1_readme` |
