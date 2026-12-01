# OVERNIGHT_REPORT_7 — work order 7 (find the bugs)

Base when started: origin/main 4bb5bd8. End: 76eee42 + this report.
Gate at end: VERIFY OK 680 tests (357 default + 323 failpoint), plus
`bash scripts/e2e.sh` = 13 E2E tests ok and `E2E OK (hboard-* temp entries
170183 -> 170183)`. All E2E tests run real processes: the actual binary as
daemon on a temp HOME and port 0, real SQLite files, real HTTP over TCP,
the real `hboard mcp` stdio shim, the real CLI for setup.

## 1. Findings by severity

| Severity | Count | Fixed | Open |
|---|---|---|---|
| P0 | 0 | 0 | 0 |
| P1 | 0 | 0 | 0 |
| P2 | 1 | 0 | 1 (F-002) |
| P3 | 1 | 0 | 1 (F-001) |

Full log with repros: docs/FINDINGS_E2E.md.

- F-001 (P3): a GET with 100 cookies gets the connection closed by hyper
  without a 4xx line; daemon stays healthy. No harm.
- F-002 (P2): `hboard file` against a dead HBOARD_URL exits 1 with the raw
  reqwest error instead of the documented exit 2 "no daemon answers ...
  hboard up" that status/pair/devices print. Failure is safe; message and
  exit code disagree with the docs. Not fixed: changing the exit code is a
  documented-contract change, which the order reserves to the owner.

No P0/P1 was found, so no FIX-<n> commits were made (the rule allowed them
only for reproduced P0/P1 defects).

## 2. Coverage matrix (X3)

Every OWNER_ROUTES entry plus /pair and /v1/call/{tool} is exercised by
crates/hboard/tests/e2e_auth_matrix.rs (3 960 cells, real daemon) and by
behaviour tests: needs-you (b4_ui_journey, w3_ui_fields, e2e_solo_day),
board (h8_web, w3_ui_fields, e2e_volume), records POST/GET (b4, c12_forms,
e2e_abuse traversal, e2e_solo_day), approvals decide (b4, c2_atomic,
b7_concurrency, e2e_solo_day summary_changed/already_decided), holds
release/reopen/withdraw (b4, c9_web, c12_forms, e2e_abuse, e2e_solo_day),
events (w3_ui_fields, e2e_solo_day export line count), status (b5_status,
s1_app, e2e_shim_cli), owner tokens (s3_enroll, s4_peer, b8_tokens,
h5_logging), owner devices + pair-codes + /pair (s5_pair, w4_wildcard,
e2e_pairing, e2e_auth_matrix), /login + /logout (f1_login, b4, s4_peer,
e2e_auth_matrix), /legacy + / + /app/ (b4, h8_web, s1_app, s2_up).

CLI subcommands (real binary, temp HOME): daemon (20+ test files), up
(s2_up, e2e_faults), mcp (f1_shim, f2_shim_protocol, e2e_shim_cli), init
(s2_up, h7_doctor), validate (s2_up, e2e_config_fuzz), token
create/list/rotate/revoke (s3_enroll, b8_tokens, e2e_*), enroll
(s3_enroll), grants + mcp-config (f1_grants, f2_grants, c3_config), file
(daemon_process, e2e_solo_day, e2e_shim_cli), status (b5_status,
e2e_shim_cli), backup/restore (h6_backup, e2e_solo_day), doctor (h7_doctor,
e2e_shim_cli, e2e_config_fuzz), export (h10_export, e2e_solo_day), pair
(s5_pair, w4_wildcard, e2e_shim_cli), devices (s5_pair, e2e_pairing,
e2e_shim_cli). Uncovered: none known; `hboard version`/--version is covered
by h11_version.

Workflows of examples/hboard: coding-task (daemon_process, e2e_solo_day,
B10 lifecycle), spec-change (e2e_solo_day), roadmap-planning /
roadmap-review (examples_all_validate + B10 example lifecycle test).
Roles planner/builder/reviewer: grants tests (f1/f2_grants) plus
builder/reviewer flows in e2e_solo_day, e2e_concurrency, e2e_shim_cli;
planner via spec-change flow in e2e_solo_day and validator tests.

Error codes: every E-CFG-* of docs/CONFIG_ERRORS.md is pinned by
crates/hboard-core/tests/config_errors.rs and fuzzed through the real
binary in e2e_config_fuzz. Runtime codes foreign_origin, source_not_allowed,
no_ui_cookie, wrong_credential, device_expired, bad_code, rate_limited,
already_decided, summary_changed, bad_secret, no_token, bad_token,
too_large, no_approval are all asserted in e2e_auth_matrix / e2e_abuse /
e2e_solo_day / e2e_pairing / s3-s5 tests. Uncovered rows: none found;
X-Forwarded-For behaviour is asserted (ignored) in e2e_auth_matrix.

## 3. E3 measurements (scenario E: 10 000 records, 100 000 events, 5 000 approvals, 300 holds; real daemon; n=50; db 13.2 MB, wal 8 KB)

| Route | p50 ms | p95 ms | Budget 200 ms |
|---|---:|---:|:---:|
| GET /v1/needs-you | 114.8 | 133.4 | pass (hotspot) |
| GET /v1/board (page of 100) | 1.7 | 1.9 | pass |
| GET /v1/events (page of 100) | 1.0 | 1.1 | pass |
| GET /v1/records/{id} | 0.2 | 0.3 | pass |
| GET /v1/status | 29.2 | 30.1 | pass |
| board, all 20 pages of 500 | worst 8.6 | — | pass |

No budget miss. Watch item: needs-you does one step+record lookup per
pending approval (5 000 here); it is the only route above 100 ms and grows
linearly with pending approvals, not with events (the W3-4a migration-6
created_at is a per-row read).

## 4. E5 authentication table (3 960 cells, real wildcard daemon)

Rule outcomes, all asserted per cell: LAN peer -> 403 source_not_allowed on
every owner/UI route regardless of credential/origin; loopback + forged
X-Forwarded-For behaves as loopback (XFF ignored); no credential ->
401 no_ui_cookie (401 no_token on /v1/call); role token on owner routes ->
403 wrong_credential; cookies on /v1/call never authenticate; forged /
truncated / wrong-case / duplicated-cookie / secret-as-Bearer never
authenticate; valid file secret or device cookie -> 200 on GETs, and POSTs
with evil or null Origin -> 403 foreign_origin; revoked device -> 403
device_expired on its next call; /pair with a bad code -> 403 bad_code
(429 rate_limited after 5 failures from one peer); /login POST with a wrong
secret -> 401 bad_secret (429 after 5). No cell authenticated wrongly; no
response contained the UI secret. Full per-cell table printed by the test
with --nocapture (E5 lines).

## 5. Seeds run

- e2_concurrent_claims_no_double_lease_seeded (HBOARD_SEED): 7 (default),
  1, 2, 3, 42, 99, 123, 777, 2026, 31337, 555 — all pass.
- e9_config_fuzz_seeded_validate_and_doctor_agree (HBOARD_SEED): 11
  (default), 1, 7, 42, 999 — all pass.
- The pre-existing seeded suites (invariants.rs, b2 validator mutations)
  keep their own HBOARD_SEED handling and were run by the gate.

## 6. What this machine cannot test, and what was done instead

- macOS, not Linux: systemd unit, /proc-based checks — not run; the
  service-manager examples are docs-only (N7, locked).
- No tailnet, no phone, no real harness (Claude Code / Codex), no real
  power loss, no second machine. Instead: loopback + the machine's LAN
  address for peer checks, a stand-in 100.64.x public_url, the real shim
  over stdio, real kill -9 (not power loss), and the injected clock for
  scenario G (b6_clock); the system clock cannot be moved here.
- kill -9 exactly during a migration, and disk-full injection: not done
  (no small tmpfs available); the migration path itself is covered by the
  v1..current sweep with backups (E7).
- 1 000 open connections: tested with 200 idle + 1 half-open (fd limits on
  this machine make 1 000 unreliable in the test runner); the daemon
  answered throughout.

## 7. Claims check

Each claim above was re-run against the pushed tree: running the gate
prints VERIFY OK 680 tests (357+323) on this tree;
`bash scripts/e2e.sh` prints E2E OK with temp entries 170183 -> 170183;
the E3/E5 numbers are the printed output of e2e_volume / e2e_auth_matrix
runs recorded in docs/OVERNIGHT_PROGRESS_7.md with commit timestamps.
Commit history: a04b403 setup, ac39213 E1, 31dedc3 E2, ce2140a E3,
07cb9fc E4, 62aa0c4 E5, 6d4c30ec E6, 97247d04 E7, a41d75e E8, e3129e7 E9,
4b61ee7 E10, 76eee42 X3 hygiene.
