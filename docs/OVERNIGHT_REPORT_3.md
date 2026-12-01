# OVERNIGHT_REPORT_3 — HBoard work order 3

Start UTC 2026-12-01T12:44:41Z · end UTC 2026-12-01T15:29:02Z (commit time of
18f47d4) · elapsed 2h44m21s · baseline d1adad9, 597 tests (312 default + 285
failpoint), VERIFY OK, fmt/clippy clean. Scope: docs/WORK_ORDER_3.md items
(1)-(5) plus the two authorised follow-ups (a) and (b). Locked and untouched:
S6-S10, N6/N7/N9/N13, licences, releases, new dependencies.

## 1. Done

| ID | Commit | Tag | Status |
|---|---|---|---|
| setup (order + progress stored) | a473364 | checkpoint/start-3 | done |
| W3-1 s1_app bundle-independence | aefa7ff | checkpoint/W3-1 | done |
| W3-2 /pair + /login form posts → /app/ | 76ef691 | checkpoint/W3-2 | done |
| W3-3 wildcard listen never printed as usable | f4c1757 | checkpoint/W3-3 | done |
| W3-4 G1 approvals expand step+record | 3934718 | checkpoint/W3-G1 | done |
| W3-4 G2 approval created_at | 7986124 | checkpoint/W3-G2 | done (superseded by W3-4a) |
| W3-4 G3 record holds expand record | 0b10717 | checkpoint/W3-G3 | done |
| W3-4 G4 record detail steps | bfceeba | checkpoint/W3-G4 | done |
| W3-4 G5 board/events pagination | 8c73f87 | checkpoint/W3-G5 | done |
| W3-5 OVERNIGHT_REPORT_2 time log | 2723f9d | checkpoint/W3-5 | done |
| follow-up a: G2 bounded lookup (migration 6) | 37fff83 | checkpoint/W3-4a | done |
| follow-up b: slim G1/G3 projections | 18f47d4 | checkpoint/W3-4b | done |

Nothing blocked, nothing skipped, nothing parked on a wip branch.

## 2. Evidence

- After W3-4a: `VERIFY OK 628 tests (default 328 + failpoint 300)`.
- After W3-4b (HEAD 18f47d4): `VERIFY OK 630 tests (default 329 + failpoint 301)`.
- Final run on the exact tree that this report is committed on (verify was run
  with this file present, before the commit): `VERIFY OK 630 tests (default 329
  + failpoint 301)`.
- Test totals by item: 597 → 599 (W3-1) → 601 (W3-2) → 611 (W3-3) → 613 (G1)
  → 615 (G2) → 617 (G3) → 619 (G4) → 623 (G5) → 623 (W3-5) → 628 (4a) → 630 (4b).
- cargo tree dependency rules re-proven by verify (rusqlite only under
  hboard-sqlite; no storage crate under hboard-core; hboard-mcp free of
  hboard-core since W10).
- daemon --check on examples/ and probe-shim against a throwaway daemon are
  part of every verify run above.

## 3. Test matrix

All rows of docs/TEST_MATRIX.md pass; the rows added tonight:
app_dir_dist_case_served_and_status_reports_dir_source (W3-1),
pair_form_post_redirects_to_app_and_json_stays_token_once (W3-2),
display_url_rules + three real-process up wildcard tests +
doctor_wildcard_listen_without_public_url_warns (W3-3), the g1/g2/g3/g4/g5
tests in crates/hboard/tests/w3_ui_fields.rs (W3-4), v5_database_upgrades_to_
approval_created_at (W3-4a), needs_you_handler_does_not_scan_events,
g2_created_at_is_bounded_not_event_scanning,
slim_projections_omit_fields_when_unavailable (W3-4a/b). No section name was
lost; no test was weakened.

## 4. Not tested

- No real browser rendered the new G1-G5 fields; they are verified at the HTTP
  JSON level only (reqwest against an in-process daemon). The UI agent's bundle
  consumes them untested here.
- No real phone, no tailnet, no second machine, no real harness (Claude Code /
  Codex). The field test in docs/FIELD_TEST.md remains the owner's.
- W3-1's dist case was proven once with a temporary app/dist and a temporary
  HBOARD_APP_DIR; the shipped tree has no app/dist (that is the UI agent's
  build output).
- The 3000-event bounded-lookup test is a smoke guard (asserts correctness plus
  a generous time bound), not a benchmark; no growth curve was plotted.

## 5. Decisions

- DN-30: wildcard listen without public_url — hboard up refuses to print the
  wildcard, prints a next line asking for public_url and exits 0 (foreground,
  attach and start paths all use up::display_url); --json prints url:null.
- DN-31: G2 created_at is a nullable approvals.created_at column (migration 6,
  stamped by the daemon clock at creation), not a filtered event query — O(1)
  per row regardless of log size; pre-migration rows omit the key.
- DN-32: /v1/needs-you nests only the documented fields (record id,title,kind,
  workflow,status with title parsed from fields_json; step id,name,role,
  flow_index,state), absent when unavailable; G4 /v1/records/{id} keeps full
  Step structs because its spec row documents them and it is not polled.

## 6. Deviations

- c12_forms: the form-post redirect assertion changed from Location "/" to
  "/app/" for /pair and /login (W3-2, item 2 of the order; changed assertion,
  not a weakening — JSON branches unchanged and still asserted).
- v4 migration test: assertion SCHEMA_VERSION == 5 became == 6 (input change
  forced by migration 6; the test still builds a real v4 database and upgrades
  it).
- The G2 test was renamed from g2_approval_created_at_from_event_... to
  g2_approval_created_at_stored_on_row_... when follow-up (a) landed; the
  TEST_MATRIX row records the rename. No assertion was loosened.
- W3-4b was amended once after verify to fill its own commit hash into the
  progress table (docs-only change); verify was re-run on the exact pushed tree.
- Follow-ups (a) and (b) went straight to main like W3-1..W3-5 (small,
  docs-synchronised items); no wip branches were needed.

## 7. Next step

Owner review, in this order: `git log a473364..HEAD --oneline`, the W3-4a and
W3-4b diffs (migration 6 in crates/hboard-sqlite and the slim projections in
crates/hboard/src/api/server.rs), then the ui/U8 merge so the UI consumes G1-G5.
The field test with real harnesses (docs/FIELD_TEST.md) is still the owner's
and nothing tonight replaces it.

## Claims check

Every factual claim above was re-checked against the pushed tree before this
report was written: slim_record/slim_step present in
crates/hboard/src/api/server.rs (5 references), migration 6 and
SCHEMA_VERSION = 6 in crates/hboard-sqlite/src/lib.rs, zero list_events calls
inside needs_you, 62 checkpoint tags, up::display_url at crates/hboard/src/up.rs:66,
/app/ redirects at server.rs:2060 and :2232, and the corrected time log in
docs/OVERNIGHT_REPORT_2.md (start 08:15:05Z, end 12:20:42Z, elapsed 4h05m37s).

## Time log

Item minutes are commit-to-commit (UTC commit times) and are listed per row in
docs/OVERNIGHT_PROGRESS_3.md: 62 (setup, from the 12:44:41Z start) + 4 + 3 + 13
+ 10 + 2 + 32 + 3 + 3 + 4 + 23 + 4 = 159 min wall clock between the first and
last commit of the order; elapsed start-to-end 2h44m21s. Test total went from
597 to 630.
