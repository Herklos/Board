# CONFORMANCE — original build prompt sections vs what exists at acbe1ed

Status: done / partial / missing. A feature with no test is partial at best.

| Prompt section | Status | Evidence |
|---|---|---|
| PL-01 Role display metadata | done | Optional plain-text title and description with E-CFG-045 validation and updated example roles |
| PL-02 Owner agents directory | done | Project-scoped roles and identity memberships, session health, machine metadata, and credential canaries in tests/owner_info.rs |
| PL-03 Owner settings and about | done | Allow-listed effective settings and build metadata in tests/owner_info.rs and tests/e2e_auth_matrix.rs |
| PL-06 Owner timing settings | done | Bounded audited writes, saved and running values, and real restart coverage in crates/hboard/tests/wo28_timing.rs |
| 1 Mission | done | docs/CONFORMANCE.md |
| 2 Ground rules (12) | partial | rules enforced in engine; no person-only HTTP test yet (F1.1) |
| 3 Labels | done | M4/M5/M6 labelled experimental beyond scope (see Scope labels below) |
| 4 Vocabulary | done | terms used in code and docs |
| 5 Scope and milestones | partial | M1–M3 done; M4 stretch built; M5/M6 built beyond scope, experimental |
| 6 Stack and repo layout | partial | layout exists; rmcp not adopted (hand-written shim); grants prints to stdout (F1.2) |
| 7 Architecture | done | workspace of 4 crates; one daemon hosts every project of daemon.yaml; shim + HTTP API — docs/ARCHITECTURE.md, tests/c8_projects.rs |
| 8 Data model | done | all tables in crates/hboard-sqlite/src/lib.rs; schema_migrations table (C1) |
| 9 Step lifecycle | done | queued/leased/verifying/accepted/needs_check/awaiting_approval + holds; gate, file and land entries execute — tests/m3.rs, c4_runs.rs, c7_entries.rs |
| 10 Workflow config | done | loader + validator with one file:line rule per check (C6); runs are pinned to the workflow snapshot and advance through step/gate/file/land entries (C4, C7) — tests/c3_config.rs, c4_runs.rs, c6_validator.rs, c7_entries.rs, daemon_process.rs |
| 11 MCP tools | done | shim negotiates protocol revisions, shared TOOLS table with grants (W9/W10) — tests/f1_shim.rs, f2_shim_protocol.rs, w9_tools.rs |
| 12 Web UI / API / credentials | done | login page, needs-you shows holds/gate approvals/needs_check/waiting spec rows with action forms, gate decide with summary hash, New item form + POST /v1/records (UI cookie only) for filing, hboard file CLI — tests/f1_login.rs, c9_web.rs, c11_web.rs |
| 13 Verification and approvals | done | frozen bar, verdicts, independence, gate approvals via UI only — tests/m1.rs, f1_boundary.rs, c7_entries.rs |
| 14 Leases, sweeper, crash safety | done | sweeper idempotent, cron schedules fire through start_run (C4), real daemon process driven over HTTP on port 0 (C10, tests/daemon_process.rs). The kill-mid-move crash matrix is H1 (tests/h1_crash.rs). scripts/verify.sh failpoint pass was 451, including ask_mid. |
| 15 Session hygiene | done | hold/release/reopen/withdraw/refreeze — tests/m3.rs; grants from roles.yaml (F1.2, F2.7) |
| 16 Teams, handoffs, landing (M4) | done (beyond scope, experimental) | tests/m4.rs |
| 17 Records and checks (M5) | done (beyond scope, experimental); N1 pinned | tests/m5.rs: reject_can_cite_a_rule_id (doctrine rule id in failing_clause), failing_sentinel_files_exactly_one_open_item (sentinel), add_fact_typed_thread (typed thread), judgement_fact_only_from_holder_or_coordinator (judgement facts: holder or coordinator only, judgement_not_allowed) |
| 18 Storage adapter | done | Store trait + SQLite + conformance suite (W6); tests use it directly |
| 19 Testing and acceptance | done | 519 tests pass (`cargo test --workspace` inside scripts/verify.sh). VERIFY OK 970 is that workspace count plus the failpoint pass (451). Section 19 names are in docs/TEST_MATRIX.md. |
| 20 Skills | missing | no SKILL.md shipped (F2.2) |
| 21 Later items | done | not built |
| 22 Work and report | partial | final report lacked Decisions/Deviations |

## Scope labels

- M1–M3: agreed v0 scope, done.
- M4 (teams, handoffs, landing): stretch — built, experimental.
- M5 (records, rules, sentinels): out of scope for v0 — built, experimental.
- M6 (tailnet source check): implemented in S4 (work order 2) — every owner/UI route checks the real peer address; the listen rule refuses public binds without `listen_all_interfaces: true`. tests/s4_peer.rs.

## Phase C additions (prompt 3: the engine runs what the YAML says)

| Step | Status | Evidence |
|---|---|---|
| C0 bug fixes B1/B2 | done | tests/c0_bugs.rs — 4 of its 5 tests fail on ece3691 (verified; see docs/DECISIONS.md C11) (c3d4272) |
| C1 schema migrations | done | schema_migrations table, upgrade + refusal tests in hboard-sqlite (002e2b4) |
| C2 atomic moves | done | Store::transact, every mutating engine method in one transaction; FailingStore fault injection — tests/c2_atomic.rs (2640342) |
| C3 daemon loads .hboard/ | done | build_engine from the project's .hboard/, `hboard daemon --check` — tests/c3_config.rs (7761085) |
| C4 runs pinned to workflow snapshot; steps from the flow; schedules via start_run | done | tests/c4_runs.rs (225a7d3) |
| C5 guards table, verification stage (D4), submitter independence (D5), verdict-counted loops (D6/D7), advance_run | done | tests/c5_guards.rs (f846323) |
| C6 validator rules for what the engine relies on | done | tests/c6_validator.rs, 14 rules with file:line fixtures (2f617ec) |
| C7 gate, file and land entries end to end | done | tests/c7_entries.rs incl. spec_change_approval_unblocks_task and roadmap_planning_files_tasks_end_to_end (499377c) |
| C8 one daemon, several projects | done | tests/c8_projects.rs (9d8c77f) |
| C9 web UI shows the new states | done | tests/c9_web.rs (a0fcb7e) |
| C10 conformance, docs, real-process test | done | tests/daemon_process.rs: real binary on port 0, "listening on <addr>" first stdout line, coding-task through one reject and one accept over plain HTTP, run done |
| C11 filing: POST /v1/records (UI cookie only), New item form, hboard file, codex mcp-config as TOML | done | tests/c11_web.rs, tests/daemon_process.rs (CLI-only setup), codex_mcp_config_is_toml_not_json in tests/f2_grants.rs |

## Phase H additions (overnight order; prompt 3 content)

| Step | Status | Evidence |
|---|---|---|
| H2 limits + rate control | done | [limits] in daemon.yaml; engine + HTTP 413/429; tests/h2_limits.rs, 11 tests (693c810) |
| H5 JSON-lines logging, no secrets | done | crates/hboard/src/log.rs (tracing removed); tests/h5_logging.rs logs_never_contain_secrets (7bd1893) |
| H3 graceful shutdown + single daemon per db | done | SIGTERM drain + WAL checkpoint + <db>.lock; tests/h3_shutdown.rs, 4 real-process tests (b7e83ae) |
| B7 concurrency stress | done | tests/b7_concurrency.rs; fixed nested_transaction race in sqlite transact() and per-request decide keys (e586497) |
| H1 crash safety | done | failpoints feature + 10 failpoints; tests/h1_crash.rs crash_matrix (includes ask_mid) + sigkill_at_random_times; h1_nofailpoints.rs proves the default binary has no failpoint path; docs/CRASH_MATRIX.md |
| H4 seeded invariant test I1-I9 | done | tests/invariants.rs; 200 seeds in 12.8s, 2000 seeds in 127s (run once), all held; found and fixed: request_approval kept a lease owner while awaiting_approval (I2) |
| H10 NDJSON export | done | hboard export --project --out [--since]; crates/hboard/src/export.rs; tests/h10_export.rs (4 tests incl. real binary) |
| H6 backup/restore (VACUUM INTO) | done | hboard backup/restore --project; hboard-sqlite backup()/restore(); tests/h6_backup.rs + hboard-sqlite/tests/h6_restore_schema.rs |
| H7 hboard doctor | done | hboard doctor [--project] [--json]; exit 0/1/2; crates/hboard/src/doctor.rs; tests/h7_doctor.rs (15 tests incl. 2 real-binary); SqliteStore::open now tightens db + WAL sidecars to 0600 (tokens live in the db since C8) |
| B5 hboard status + /v1/status | done | owner-only GET /v1/status (UI cookie, role token 403); CLI screen + --json, exit 0/2; Store::schema_version trait method; parse_epoch in core clock; tests/b5_status.rs (3 real-process tests) |
| H8 untrusted text + web surface | done | full header set (CSP default-src 'none' + base-uri/frame-ancestors, nosniff, origin-only referrer, no-store) on daemon responses via middleware; cookie HttpOnly SameSite=Strict; every UI POST checks Origin/Host against the bound address (403 foreign_origin); decide refuses summary_changed (409); all 6 SKILL.md carry "## Untrusted text"; tests/h8_web.rs (6 tests) |
| H9 threat model | done | docs/THREAT_MODEL.md: assets, actors, trust boundaries, 16-row threat table with test names, three plain facts, not-defended list; KC12 closed (DN-52) |
| H11 version + changelog | done | build.rs (no deps) embeds short git sha + dirty flag + schema parsed from hboard-sqlite; hboard --version and hboard-mcp --version print `<name> <semver> (<sha>[-dirty], schema <n>)`; CHANGELOG.md (keep-a-changelog); docs/RELEASE.md release checklist; tests h11_version.rs + hboard-mcp/tests/version.rs |
| B8 token lifecycle | done | hboard token list/rotate/revoke (revoke existed); NEW: every /v1/call authenticates the token (Engine::authenticate_call) so a revoked/rotated-out token gets bad_token on its next call — previously only join checked the token; a lease held by a revoked token is not freed at once (expires normally, pinned by test); list never prints a secret; tests/b8_tokens.rs (3 tests) |
| N2 after ordering | done | record fields `after: [ids]` (file_record_with_after) and batch file_items with index-based after; claim_next skips until every predecessor run is done (typed after_pending); unknown_after / after_cycle (DFS) at file time; failed or withdrawn predecessor holds successors with reason predecessor_failed:<id> (needs-you); tests/n2_after.rs (5 tests) |
| N4 resources with capacity | done | optional .hboard/resources.yaml (`resources: {name: {capacity, lease_minutes=30}}`); step entries may list `uses: [names]` (validator E-CFG-026: non-empty list, names must exist, no duplicates, step entries only; E-CFG-039 capacity>=1; E-CFG-040 lease_minutes>=1); migration 4 adds resource_leases; claim acquires all-or-nothing in the claim transaction (full resource -> step stays queued, oldest first, typed resource_busy); DN-92 also returns resource_busy, with no lease, when an older queued step or an older verifying step that does not already hold a lease wants the same resource and is still reserved (a session of that role and team, or no such session until created_at plus that resource's lease_minutes; age is steps.rowid); leases renewed by heartbeat, released at submit, on verdict, on sweeper expiry, on hold and on withdraw; invariants I10 (active leases per resource <= capacity) and I12 (no newer lease while an older waiter is still reserved) in tests/invariants.rs; tests/n4_resources.rs (8 tests) + v3_database_upgrades_to_resource_leases |
| S1 app bundle under /app/ | done | build.rs embeds app/dist (or app/placeholder) as APP_FILES, std-only; GET /app 308->/app/, GET/HEAD /app/ + /app/{*path}, other methods 405; extensionless fallback to index.html, unknown extension 404; path safety checked after one and two rounds of percent-decoding (404, never 400); HBOARD_APP_DIR override read per request with canonicalise+prefix check (symlink out = 404), missing index.html refuses start with E-CFG-041 before binding; own CSP constant + nosniff + no-referrer on /app/, /login page unchanged (mw skips /app by path prefix); cache: hashed names immutable, index/fallback no-cache+ETag+304; /v1/status gains app.source/hash; tests/s1_app.rs (9 tests incl. 2 real-process) |
| S2 hboard up + init from binary | done | build.rs embeds examples/hboard (EXAMPLES_FILES), CARGO_MANIFEST_DIR gone from src (source-grep test); daemon.addr discovery file (mode 600, removed on graceful exit); shared resolve_url order (--url, HBOARD_URL, daemon.addr-if-answers, listen, default); `hboard up [--foreground] [--json]` exit 0/1/3, own process group, daemon.log mode 600, 50ms log polling with 10s ceiling; tests/s2_up.rs (9 tests, real processes) |
| S3 enroll + tokens through the daemon | done | owner routes POST/GET /v1/owner/tokens, POST .../revoke, POST .../rotate (UI cookie; role token 403 wrong_credential; foreign Origin 403); `hboard token ...` is a client when a daemon answers, direct db otherwise (one {"event":"direct_db"} stderr line, --direct forces it + warning); `hboard enroll <role> --machine <m> [--harness claude-code|codex|none] [--dir] [--rotate] [--env-file] [--json]` exit 2 no daemon / exit 4 exists; migration 5 agents.created_at/revoked_at, revoke is a soft delete (row stays for the owner list, token refused bad_token at once, lease expires normally); HBOARD_AUTOSTART=1 starts the daemon from `hboard mcp` on loopback URLs only; tests/s3_enroll.rs (8 tests incl. 5 real-process) + hboard-mcp/tests/autostart.rs (3 unit) + conformance revoke pin |
| S4 real peer address, public_url, listen rule, login limiter | done | daemon serve inserts ConnectInfo from the accepted socket (DN-42); in-process tests still use into_make_service_with_connect_info; OWNER_ROUTES table drives router + tests; peer_allowed (loopback 127/8+::1, 100.64.0.0/10, fd7a:115c:a1e0::/48, v4-mapped canonicalised) on every owner/UI route -> 403 source_not_allowed; amendment-1 GET routes gated too (401 no_ui_cookie / wrong_credential); /v1/call NOT peer-gated (role tokens only); public_url in daemon.yaml (E-CFG-042) accepted by origin_ok host+port, Secure cookie when https; check_listen refuses non-loopback/tailnet listen before binding (E-CFG-043) unless listen_all_interfaces; 5 failed logins/peer/60s -> 429 Retry-After, success resets, table capped 1024, injected clock; doctor fails on refused listen and warns when non-loopback listen lacks public_url; tests/s4_peer.rs (12 tests incl. forged-peer route table + real-process listen refusal) + public_url_shape_is_validated + h7_doctor wildcard case |
| S5 device sessions and pairing | done | ~/.hboard/devices.db (own schema v1, mode 0600, hashes only) via DeviceStore trait in hboard-core + DevicesDb in hboard-sqlite; POST /v1/owner/pair-codes mints a 128-bit code valid 300 s (shown once); GET /pair?code= answers 303 to /pair with the code in a short-lived HttpOnly cookie and never consumes or logs it; GET /pair renders the confirmation page; POST /pair consumes atomically (one winner), mints a device session (256-bit token, hash stored, in-memory active set updated synchronously), answers cookie+303 for browsers or the token once as JSON; device tokens work as hboard_ui cookie or Bearer on every owner route; file secret counts from loopback only (tailnet peer gets 403 pair_required on /login); revoke/idle-expiry refuse the next call with 403 device_expired; bad codes share the login limiter (429); device_idle_days in daemon.yaml (E-CFG-044 if < 1); hboard pair [--label --qr/--no-qr] prints the link (public_url host when set) and pipes it to qrencode's stdin, never argv; hboard devices list/revoke <id-or-unique-prefix>; doctor checks devices.db mode + active count; tests/s5_pair.rs (20 tests incl. 2 real-process) + devices_schema.rs (4) + h5_logging pair canaries |
| W3-4 G1-G5 UI API fields (ui/U8 UI_API_REQUESTS) | done | /v1/needs-you approvals gain step+record (G1) and created_at from the request_approval event, omitted for older rows (G2); record holds gain record, team/unresolved holds omit it (G3); /v1/records/{id} gains steps in run/flow order via new Store::list_steps_for_record (G4); /v1/board and /v1/events accept limit+after with opaque next_after (board-<project>-<id>, events-<seq>), 400 on malformed/wrong-project cursors, response shape unchanged without params (G5); tests/w3_ui_fields.rs (6 tests) |
| W5-5 dashboard entry points | done | GET / checks the peer first and returns 303 to /app/ with the query and Cache-Control: no-store (every build; the legacy dashboard was removed, DN-41). The route is in OWNER_ROUTES and covered by the route table and real-process tests. |
| F-001 cookie flood gets a status line | done | DN-42. Daemon HTTP/1 loop sets half_close and max_headers 1024 and inserts ConnectInfo. Middleware refuses more than 100 header fields or 64 cookie pairs with 431 JSON `headers_too_large` and Connection: close, before handlers, so it is not a login attempt. tests/e2e_abuse.rs e4: one cookie with write shutdown is 401; 100 pairs, 1000 pairs and 200 Cookie headers are 431; six flood logins leave the next bad login at 401. |
| KC12 hostile text is data | done | DN-52. tests/kc12_hostile_text.rs (engine, no daemon, plus in-process `POST /v1/records` and `/v1/call`). Sanitized fields follow DN-2. Cited ids, the source note, `failing_clause` and `reason_code` are raw. Over-limit is `too_large` with no partial write. Backup, restore and NDJSON export keep the stored bytes. |
| needs-you latency at 5,000 pending | done | DN-91. `GET /v1/needs-you` parses each `created_at` once and writes the approval bytes directly. The JSON and the DN-37 order are unchanged. tests/e2e_volume.rs keeps the debug p95 budget at 200 ms. Unit tests `pending_order_matches_the_value_sort_on_a_random_set`, `approval_projection_matches_the_value_bytes`, and `hand_written_inbox_matches_serde`. |

## Content storage (work order 17)

| Step | Status | Evidence |
|---|---|---|
| PL-10 content adapter | done | Core `ContentStore`, capability flags, canonical SHA-256 vectors, and the adapter-independent content conformance suite behind `testing`. |
| PL-11 SQLite content storage | done | SQLite runs the content suite. The v7 upgrade fixture checks the automatic backup. Engine integration tests cover a committed approval during an outage, one successful publication after recovery, and a crash before publication. |

## Multi-project identities (work order 18)

| Step | Status | Evidence |
|---|---|---|
| PL-50 named token identities across project stores | done | Create, show, revoke, per-project roles, wrong-project join, insert rollback and doctor reconciliation |
| PL-51 multi-project harness enrollment | done | Repeated `--project` flags assign one role credential across the selected projects. The generated Claude Code and Codex files bind a shim per project and forward `HBOARD_TOKEN`. Exact fixtures and project authorization are covered in `tests/c8_projects.rs`. |
| PL-52 shared roles library | done | Resolve role references, inherit display text and reject widening |

## First run (work order 13)

| Step | Status | Evidence |
|---|---|---|
| W13-1 stale daemon, restart, stop | done | `/v1/status` carries version, commit, pid, and listen. `up`, `status`, and `doctor` warn on stderr when the running identity differs. `up --json` adds `stale` and keeps exit codes 0, 1, 2, 3. `restart` and `stop` signal only a proved hboard daemon owned by the current user. `stop` with nothing listening exits 0. DN-51. tests/w13_first_run.rs: `stale_daemon_is_reported_on_up_status_and_doctor`, `same_binary_is_not_stale_and_restart_keeps_the_database`, `restart_refuses_a_non_hboard_listener`, `stop_is_a_noop_when_nothing_is_listening`. |
| W13-2 project directory vs daemon home | done | `up`, `daemon`, `init`, `validate`, `enroll`, `doctor`, and `grants` exit 2 before acting when `.hboard` is the daemon home. Config errors name the full path. `up` and `daemon --check` print project name, directory, and role names. DN-51. tests/w13_first_run.rs: `daemon_home_is_refused`, `fresh_directory_inits_and_validates`, `empty_roles_names_the_file`, `daemon_check_names_projects_and_an_empty_list`. |
| W13-3 enroll and launch | done | `enroll` writes the harness files and the mode 0600 env file, then prints one shell and a launch command whose path exists. `launch` puts the token in the child environment only. DN-50 is proposed, not accepted. tests/w13_first_run.rs: `enroll_prints_bash_and_fish_and_launch_hides_the_token`. |
| W13-4 either harness, independence | done | Builder on Codex and reviewer on Claude Code is accepted over HTTP. Both on one family is refused on `verify` with `same_family`. Doctor compares generated harness files with the project's roles file. DN-51. tests/w13_first_run.rs: `reverse_harness_pairing_accepted_and_same_family_refused`. The original pairing stays in tests/daemon_process.rs. |
| W13-5 pair hint, bind warning, reachability | done | Missing `qrencode` prints brew and apt hints. `up` and `doctor` warn when `public_url` is off loopback while the daemon is bound to loopback, and when the running bind disagrees with the daemon config. `up` prints one reachability line on stderr. DN-51. Covered by `enroll_prints_bash_and_fish_and_launch_hides_the_token` (pair hint) and `same_binary_is_not_stale_and_restart_keeps_the_database` (public_url warning and bind drift). |

## Routing, drift, and the backup mirror (work order 19)

| Step | Status | Evidence |
|---|---|---|
| PL-12 routing and validation | done | DN-53, DN-54. `content:` and `adapters:` in daemon.yaml. Missing `content:` stays on SQLite. E-CFG-050 through E-CFG-055. Doctor lists adapter capabilities and fails on a refused route. `GET /v1/settings` adds `engine_adapter`, routed `content_adapters`, and `content_routing`. Only `sqlite` is built. tests/routing_config.rs. |
| PL-13 drift detection | done | DN-55. Migration 10 `content_drift`. Reconcile on the sweeper and on `GET /v1/records/{id}` (`drifted`). Needs-you `drift` offers adopt and overwrite. Neither writes approved content. Canon selection drops drifted ids. An adapter without `external_edit_detection` never marks drift. The outbox still publishes once. tests/pl13_drift.rs. |
| PL-14 backup mirror | done | DN-56, DN-57. Snapshot, NDJSON tail, manifest. `dir` and shell-free `command` targets. Retention keeps the newest set and the newest verified set. `hboard mirror status`, `run`, `verify`, and `restore --from-mirror`. Devices and token stores are opt-in. The UI secret is never copied. tests/pl14_mirror.rs. |
| PL-15 visibility | done | DN-58. Doctor warns when the newest verified set is older than twice the snapshot schedule. `GET /v1/settings` `backup` lists target name and type, last success and failure, newest set age and size. No path and no command argv. |

## Work loop (work order 22)

| Step | Status | Evidence |
|---|---|---|
| PL-70 peek, loop settings, counters | done | `select_queued` and `select_verifying` are the read-only filters. `claim_next` calls them, then `acquire_resources` (DN-92 included, unchanged). `peek_work` uses the same filters, checks availability without a lease, and writes nothing (`peek_matches_claim_next_and_writes_nothing`). Optional `loop:` defaults and E-CFG-056 through E-CFG-060 (`work_loop_settings_are_checked`). Migration 11 and a reopen (`session_loops_upgrade_from_schema_9_and_reopen`). `GET /v1/agents` carries `loop`. DN-80, DN-82, DN-85. |
| PL-71 hook stop and session-start | done | One decision core, two adapters. `hboard hook stop` and `hboard hook session-start`. Fail-open on a missing daemon, a timeout, or a bad reply. Canary token and UI secret stay out of stdout, stderr, files, and the daemon log. DN-81, DN-83. tests/wo22_work_loop.rs. |
| PL-73 wait_for_work | done | Experimental, daemon accepts it for every role, grants omit it. Wakes on new work, caps at 300 seconds, renews the session, returns on shutdown. DN-84. |
| PL-74 queue on submit and verify | done | `submit` and `verify` results gain `queue.claimable`, and `next` when that count is above zero. Existing fields stay. Covered by the decision-table test. |
| PL-75 one standing text | done | `STANDING_TEXT` is the skill paragraph in the six SKILL.md copies. `shipped_roles_keep_loop_defaults_and_skills_share_one_text` fails if they diverge. |
| PL-77 recipes and field-test script | partial | `ROLE_RECIPES_TEXT` is in the six SKILL.md copies, each recipe with its official URL and read date (2026-12-03). `scripts/field-loop.sh` and its fish twin write only the file the owner names. The five unverified questions are not answered, so the observed cells in `docs/FIELD_TEST.md` are empty. DN-107. |

## Project management (work order 20)

| Step | Status | Evidence |
|---|---|---|
| PL-20 kinds and typed links | done | Input `phase` stores `roadmap_phase`. Epic, release, milestone, risk, and idea validate when a revision is proposed. The link vocabulary applies to those kinds and to object-shaped links on a phase. Legacy bare-id arrays stay valid. DN-59, DN-62. tests/pl20_pm.rs: `kinds_accept_valid_revisions_and_refuse_bad_fields`, `links_refuse_each_violation_and_keep_legacy_phase_ids`. |
| PL-21 guards | done | `links_resolve`, `no_dependency_cycle`, `dates_ordered`, `epic_has_acceptance`, and `release_content_done` are in `ALL_GUARDS`. Cycle detection is iterative, including a diamond and a 10,000-node chain. DN-61. tests/pl20_pm.rs: `guards_refuse_and_accept`, `dependency_cycles_cover_a_diamond_and_a_10000_node_chain`. |
| PL-22 workflows and roles | done | Examples `roadmap-change`, `release-prepare`, and `release-run`. Roles `roadmapper`, `releaser`, and `challenger` (`independent_of: roadmapper`). Team `planning`. The `independent_of` grammar is unchanged. DN-60, DN-65, DN-66. `hboard daemon --check` on the example configuration. tests/pl20_pm.rs: `pm_roles_keep_independence_for_roadmapper_and_releaser`. |
| PL-23 owner proposals | done | An owner file enters after `draft`, still runs check and review, and still needs the owner gate. The approved pointer stays put while a proposal is pending. Restore is a new proposal. An adapter outage leaves the approval in place and publishes the revision once. DN-64. Invariants I13 and I14. tests/pl20_pm.rs: `owner_proposal_leaves_the_approved_revision_unchanged_while_pending`, `approved_revision_bytes_are_immutable`, `adapter_outage_keeps_the_approval_and_publishes_once`. |
| PL-24 decomposition | done | Filing a task whose source is an unapproved epic returns `epic_not_approved`. An approved epic's brief files tasks with `part_of`. An epic is done only when every such task is accepted, evaluated by code. DN-63. tests/pl20_pm.rs: `epic_is_done_only_by_its_tasks_and_decomposition_files_them`. |
| PL-25 roadmap and release reads | done | `GET /v1/roadmap`, `GET /v1/releases`, and `GET /v1/releases/{id}` take the owner credential, send `Cache-Control: no-store`, and page like `/v1/board`. tests/pl20_pm.rs: `roadmap_and_releases_reads_follow_the_board`. app/docs/UI_API_REQUESTS.md. |
| Doctor without a PM drafter | done | A valid board whose workflows name the new kinds, and whose roles do not write them, still passes `daemon --check` and `hboard doctor` warns `PM items have no drafter`. tests/pl20_pm.rs: `doctor_warns_when_pm_kinds_have_no_drafter`. |

## Product documents (work order 21)

| Step | Status | Evidence |
|---|---|---|
| PL-30 product kinds and decision lifecycle | done | `vision`, `persona`, `design`, `experience`, and `decision` with `supersedes`. An accepted decision is not edited in place. Approving a successor marks the old decision superseded in the same transaction. Planner rows with none of the product keys stay valid and map to accepted or proposed. DN-69, DN-73. No new migration. Schema stays 11. Migration 11 `session_loops` is not rewritten. tests/d1_product.rs and product unit tests. |
| PL-31 product-change, roles, guards | done | Example workflow `examples/hboard/workflows/product-change.yaml`. Roles strategist, designer, and critic. Critic is `independent_of` strategist only. The design team lists the workflow. Guards `schema_valid`, `references_resolve`, `tokens_valid`, `contrast_ok`, and `no_orphan_tokens`. DN-70, DN-71. |
| PL-33 document read API | done | Owner `GET /v1/documents`, `GET /v1/documents/{id}`, and `GET /v1/documents/{id}/revisions`. Status is current, pending, drifted, or superseded. The approved body stays while an edit is pending. A line diff is computed in process. DN-74. |
| PL-34 token export | done | `hboard tokens export` of the approved revision in json, css, and dtcg. Pending revisions are not exported. DTCG matches Design Tokens Format Module 2025.10. DN-72. `docs/DESIGN_TOKENS.md`. |

## Questions (N3)

| Step | Status | Evidence |
|---|---|---|
| Ask, answer, and pass up | done (daemon); UI pending | Experimental tools `ask`, `answer_question`, and `pass_up`. Migration 12 adds `questions`. `SCHEMA_VERSION` is 12. Migrations 8 through 11 are not rewritten. DN-47, DN-48, DN-49. Invariant I15 (I12 stays DN-92, I13 stays ships_in, I14 stays the content pointer). Needs-you appends `questions` after `drift`. Approval bytes stay hand-written. tests/n3_questions.rs (18), `schema_9_database_keeps_its_row_and_writes_pre_v9_backup`, and `ask_mid` inside `crash_matrix`. scripts/verify.sh on that commit: workspace 496 passed, VERIFY OK 924 (default 496 + failpoint 428). `docs/N3_UI_CONTRACT.md`. |

## Packaging (N7)

| Step | Status | Evidence |
|---|---|---|
| User-level install and host archive | partial | `bash scripts/release.sh` and `fish scripts/release.fish` build a host archive under dist-release after the UI build. `bash scripts/install.sh` and `fish scripts/install.fish` check SHA256SUMS before copying the binary or writing a unit. Uninstall is `bash scripts/uninstall.sh` and `fish scripts/uninstall.fish`. Shared helpers are `scripts/packaging-common.sh`. Units are packaging/hboard.service and packaging/dev.hboard.daemon.plist. DN-87, DN-88, DN-89, DN-90. No new migration. On this Mac, tests/n7_packaging.rs loads the user agent, `hboard doctor` exits 0, and launchd starts a new pid after the first one stops. The Linux systemd runtime was not started. systemd-analyze is absent, so that lint returns early. scripts/verify.sh on this tree: workspace 519 passed, VERIFY OK 970 (default 519 + failpoint 451). |

## Daemon maintenance (WO-34)

| Step | Status | Evidence |
|---|---|---|
| Supervised lifecycle | done | PID-matched launchd and systemd user routing, detached restart, and honest stop. Live launchd and fixture-backed systemd coverage. DN-112. |
| All-store snapshots | done | Non-migrating project and daemon SQLite snapshots, hashed manifest, owner-only permissions, and unchanged single-project backup. DN-112. |
| Local rebuild and rollback | done | `scripts/rebuild.sh`, `scripts/rebuild.fish`, [runbook](RELEASE.md#rebuild-a-local-install), and the WO-34 test matrix. No schema change. DN-112. |

## Work-loop enrollment and inbox (WO-25)

| Step | Status | Evidence |
|---|---|---|
| PL-72 enroll writes hook configuration | done | Claude Code settings and Codex hooks goldens, one-word launch lines, user-reviewed Codex trust. DN-98. |
| No-progress session in Needs you | done | Live daemon inbox and byte-writer tests. DN-99 and `docs/LOOP_UI_CONTRACT.md`. |

## Organization documents (PL-53 and PL-54)

| Step | Status | Evidence |
|---|---|---|
| Inherit approved product documents and freeze at claim | done | DN-100 through DN-102. Direct sources, approved overrides, role isolation, drift exclusion and frozen snapshots. Schema version 12. |
| Diagnose inherited sources and canon snapshot storage | done | DN-103. Doctor warns on unavailable sources and snapshots above 64 MiB per project. |
| Publish read-only organization fields for PL-55 | daemon done | [Organization UI contract](ORG_UI_CONTRACT.md). Settings, all-project Agents, record detail, approvals and canon preview. |

## Inbox read errors and hook PATH (WO-31)

| Step | Status | Evidence |
|---|---|---|
| A failed stuck-session read is visible in Needs you | done | `stuck_sessions` is JSON `null`, HTTP 200, other sections unchanged. Successful bytes unchanged. DN-104 and `docs/LOOP_UI_CONTRACT.md`. `GET /v1/needs-you/all` was absent from `origin/main`, so the rule is not applied there yet. |
| Doctor warns when the enrolled hook cannot find the running `hboard` | done | One check per role with enroll's hook commands. Same binary is ok. Missing or different binary warns with fish and bash PATH lines. No file written, no process started. DN-104. |

## Harness check after enroll (WO-32)

| Step | Status | Evidence |
|---|---|---|
| Doctor accepts the hooks enroll writes | done | The expected settings body is built with the same hook merge enroll runs, only when the file holds the enrolled hooks. Enrolled Claude Code and Codex give no harness warning. DN-105. |
| Doctor still warns on a changed harness file | done | Changed grant, project binding, hook command, duplicated hook, hook on another event, and a wrong Codex `hooks.json` command each warn. DN-105. |

## Planning proposals and proposed documents (WO-27)

| Step | Status | Evidence |
|---|---|---|
| pm_diff binds to the proposal captured when the gate opened | done | Unit: a later record edit does not change the diff. Real daemon: an edit proposal on the pending record was refused (`proposal_pending`) and the first lines of the diff were unchanged. DN-106. |
| pm_diff for a new item is against empty content | done | Every line of the diff is an addition. Real daemon: the epic and the release diffs are all `+` lines. DN-106. |
| pm_diff for a change to an approved item | done | Real daemon: a proposed edit to an approved epic shows `-` and `+` lines against the approved revision. |
| pm_diff absent for other approvals | done | Product kinds get no field. A release-run gate is a planning gate, so it does get `pm_diff`. DN-106. |
| pm_diff is bounded | done | Limit 4096 bytes, explicit `[truncated: ...]` marker. DN-106. |
| proposed only while pending or drifted | done for pending; drifted not tested | Real daemon: `proposed` present while the gate is open, absent when current. The drifted branch has no test. DN-106. |
| initial release workflow reaches the final gate from an owner draft | done | Real daemon: release-initial approved (planned to approved), then release-run from an owner draft reached released. |
| release-prepare guard unchanged | done | No change to release-prepare.yaml or its requires. |
| no migration | done | The existing content_proposals table is used. Migration 13 stays free. |
| release-initial ships in the example tree | done | `init_writes_release_initial_workflow` compares `write_examples` with the example. Bare `hboard init` does not copy it. |

## Landing proof (WO-30b)

| Step | Status | Evidence |
|---|---|---|
| N5 (WO-30b) | done | Experimental landing tools compare the exact tree of a reachable trunk commit, release the lease atomically and reopen conflicts. See `docs/LANDING_TOOLS.md` and `tests/wo30_landing.rs`. |

## Questions API and cross-project inbox

| Step | Status | Evidence |
|---|---|---|
| WO-33 N3-1 to N3-3 | done | Owner record shows all question states, owner inbox carries cleaned notes and asker roles, and migration 13 preserves legacy rows with a backup. |
| WO-33 N3-4 | compatible behavior retained | The merged UI handles different-text replay from the existing HTTP 200 success body and reloads. Same-text replay and withdrawn refusal are covered. |
| PL-56 (WO-26) | done | The owner aggregate reuses the project projection, preserves project and item order, and reports unavailable projects. Actions still go through their project's existing routes. |

## Session adapters (WO-I1)

| Step | Status | Evidence |
|---|---|---|
| PL-81 attach session adapter | done | `SessionAdapter` names the current connection mode. `GET /v1/agents` emits `session_adapter: "attach"` immediately after `loop`. DN-111. |
| PL-91 OpenCode on-demand servers | done | Shared admission cap, no-model warmup and MCP check, monotonic idle stop, human-wait preservation, and rate-limited RSS. Fake-server tests and shared-lock gate passed. DN-240 through DN-244. |

## Agent telemetry (WO-37)

| Step | Status | Evidence |
|---|---|---|
| Presence history and uptime | done | `session_presence` (migration 14), interval math in `engine/telemetry.rs`, `GET /v1/agents` and `/all` carry `uptime`. DN-115, [contract](AGENT_TELEMETRY_CONTRACT.md). |
| Usage counters and tokens | done | Migration 15, in-memory counts flushed by the sweeper, `usage` and `tokens` on identities, `calls` and `tokens` on sessions. |
| Host details | done | Migration 16, `os`, `arch`, `harness_version` on sessions and machines. |
| Role text editing | done | `GET` and `PATCH /v1/roles/{name}`, DN-116 (`wo37_daemon.rs`). |
