# Overnight report 8

Work order: docs/WORK_ORDER_8.md (saved verbatim; `*_ORDER*` files are excluded from b1_readme by name).
Base: origin/main at `3dcf9027ca50698c9a8490caaf4a1ef7e49f5cda` at start (2026-12-02T07:24:21Z). All work was done in a clean worktree of that base because the main checkout held another agent's uncommitted lint pass; that pass landed on main as `9192f64` while this order ran, and every item here complies with the new lint floor (missing_docs/pedantic/indexing/as_conversions/print_stdout deny, `#[expect]` exception form).

| Item | Commit | Tag | Gate on that tree |
|---|---|---|---|
| setup | `6d30f8b` | `checkpoint/start-8` (base `3dcf902`) | `VERIFY OK 680 tests (357 + 323)` |
| W8-1 needs-you batch | `6b9e73a` | `checkpoint/W8-1` | `VERIFY OK 682 tests (358 + 324)` |
| W8-2 exit 2 alignment | `3e79ba1` | `checkpoint/W8-2` | `VERIFY OK 682 tests (358 + 324)` |
| W8-3 44 px controls | `767138f` | `checkpoint/W8-3` | `VERIFY OK 684 tests (359 + 325)` |
| W8-4 E2 50 x 100 seeds | `043c880` | `checkpoint/W8-4` | `VERIFY OK 684 tests (359 + 325)` |
| report (this file) | see `checkpoint/end-8` | `checkpoint/end-8` | `VERIFY OK 684 tests (359 + 325)` |

Final `bash scripts/e2e.sh` on the pushed tree (`043c880`): all 10 e2e files ok, `e2e_concurrency` 3 passed in 10.1 s including the 50 x 100 test, `E2E OK (hboard-* temp entries 184760 -> 184760)`.

## W8-1 — the per-approval query in needs-you is gone

`GET /v1/needs-you` ran one `get_step` + one `get_record` per pending approval (and one `get_record` per record hold) — the E3 watch item (p95 133 ms at 5 000 approvals). The `Store` trait gained `list_steps_by_ids` / `list_records_by_ids`; `SqliteStore` and `TxView` implement them as one `IN (...)` query, other adapters keep a per-id fallback. `needs_you` now expands all steps and records of the pending approvals (and of the record holds) in one batched query each; the response shape is unchanged (orphan approvals still omit `step`/`record`).

Evidence: `w8_needs_you_statement_count_does_not_grow_with_approvals` (crates/hboard/tests/w3_ui_fields.rs) counts SQL statements around the route with 2 vs 52 pending approvals. Pre-fix it fails for the right reason: `10 statements with 2 approvals, 110 with 52`. Post-fix: flat, passes. Existing needs-you tests stay green (`g1_...` orphan approval, `needs_you_does_no_event_queries_with_3000_unrelated_events`).

## W8-2 — daemon-needing subcommands all exit 2 when no daemon answers (F-002 closed)

`hboard file` against a dead URL exited 1 with the raw reqwest error. Now `cmd_file` pre-checks `url_answers` and both the pre-check and the request-error path (daemon vanishing between the two) exit 2 with `no daemon answers at <url> ...; start it with: hboard up`, via the new `exit_no_daemon` / `exit_no_daemon_err` helpers. The same request-error alignment was applied to `cmd_pair`, `cmd_devices` and `cmd_enroll`. `cmd_status` already exited 2 (message kept — b5 asserts it); `hboard token` keeps its documented direct-database fallback.

Evidence: `e8_cli_misuse_exit_codes_no_daemon` (crates/hboard/tests/e2e_shim_cli.rs) now asserts exit code exactly 2 plus the `start it with: hboard up` hint for `status`, `status --json`, `file`, `pair`, `devices`, `enroll`. Pre-fix it fails on `file`: `ExitStatus(unix_wait_status(256)) (Error: reqwest::Error { ... ConnectionRefused ... })`. README section 3b documents the exit 2 for `file`; docs/FINDINGS_E2E.md marks F-002 fixed in `checkpoint/W8-2`. F-001 (P3) stays open.

## W8-3 — /pair and /legacy controls are at least 44 px

New shared `TOUCH_TARGET_CSS` (crates/hboard/src/web/pages.rs): `min-height:44px;min-width:44px` on `button,input,select,textarea` and 44 px nav links. It is in the `<head>` of `render_index` (`/legacy` and the placeholder root) and of the `/pair` page, which also gained charset + viewport meta. CSP already allows inline styles (`style-src 'unsafe-inline'`), so no header change. The Exact app under `/app` is untouched (the UI agent owns it).

Evidence: `pair_page_controls_are_at_least_44px` (s5_pair) asserts the `/pair` page carries the 44 px rule and a button; `ui_full_journey_form_posts` (b4_ui_journey, real daemon process) asserts the `/legacy` body contains `min-height:44px`. Both pass.

## W8-4 — E2 redone at 50 agents x 100 seeds with kill -9 at random moments

`e2_50_agents_100_seeds_random_kill9` in crates/hboard/tests/e2e_concurrency.rs, behind `#[ignore]`, run by `scripts/e2e.sh`. One real daemon process; 50 agents (one token + one session each, stored in the project db so they survive restarts); 100 seeds = `HBOARD_SEED` base (default 7) + 0..`HBOARD_E2_SEEDS`-1 (default 100). Per seed the seeded xorshift picks a kill phase: no kill, kill before filing, after filing, mid-claim (0-39 ms into the in-flight claims), or after the claims; every kill is a real `kill -9` followed by a restart on the same home and database via the new `Fx::restart` (which keeps the fixture's CleanDir guards — rebuilding the Fx would have deleted the temp dirs under the running daemon). Each seed files 50 records over HTTP and fires 50 concurrent `claim_next` calls with seeded order and unique Idempotency-Keys.

Invariants asserted: within a seed all claimed step ids distinct; across the whole run all `claim` events carry distinct `step_id` (no step ever leased twice, even across kill -9); event seq monotonic; `file` event count == 50 x seeds; needs-you and board answer 200 after every restart. Measured: 100 seeds in ~10-12 s, no leftover daemons or temp dirs.

The in-gate smoke `e2_concurrent_claims_no_double_lease_seeded` is unchanged, and `e2_kill9_restart_nothing_decided_twice` now restarts through `Fx::restart`, so its restart really reopens the same database files.

## Seeds run

W8-4: base `HBOARD_SEED=7`, seeds 7..=106 (100 seeds), plus validation runs with `HBOARD_E2_SEEDS=2` and `5` during development.

## Claims check (run against the pushed tree)

- Gate: `bash scripts/verify.sh` on `043c880` + this report commit -> `VERIFY OK 684 tests (default 359 + failpoint 325)`.
- E2E: `bash scripts/e2e.sh` -> `E2E OK (hboard-* temp entries 184760 -> 184760)`, e2e_concurrency 3 passed in 10.1 s.
- W8-1: `cargo test -p hboard --test w3_ui_fields` -> 10 passed, incl. `w8_needs_you_statement_count_does_not_grow_with_approvals`.
- W8-2: `cargo test -p hboard --test e2e_shim_cli e8_cli_misuse` -> ok (exit 2 for all six subcommands).
- W8-3: `cargo test -p hboard --test s5_pair --test b4_ui_journey` -> 21 passed, incl. `pair_page_controls_are_at_least_44px` and the `/legacy` assertion in `ui_full_journey_form_posts`.
- W8-4: `cargo test -p hboard --test e2e_concurrency -- --include-ignored` -> 3 passed in ~12 s.

## Limits of this machine / what was not done

macOS only (no Linux run), no phone and no tailnet, so the 44 px rule is asserted in the served HTML, not measured on a device; the Exact app's own touch targets are the UI agent's. No new dependency, no schema change, no contract change: the needs-you response shape and all exit codes except the F-002 alignment (documented contract) are unchanged.
