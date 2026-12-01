# OVERNIGHT_REPORT_4 — HBoard work order 4 (W4-1, W4-2)

Start: main pulled to 3db0967 (ui/V6 merged). One pre-existing local commit
from this session, 9b793cc ("Fix pagination and wildcard startup after Work
Order 3 review", not yet pushed, no app/ changes), was rebased onto 3db0967,
verified (VERIFY OK 624 tests, 326+298) and pushed as 9b793cc'. End: f993eea.
Elapsed: under one hour. Scope: W4-1 and W4-2 only, as authorised. app/ was
treated as read-only; no UI branch was merged.

## 1. Done

| ID | Commit | Tag | Line |
|---|---|---|---|
| setup | 9b793cc' | — | ui/V6 merge 3db0967 + the local review-fix commit, verified and pushed |
| W4-1 | 6a2ac4d | checkpoint/W4-1 | wildcard listen also accepts 127.0.0.1/localhost/[::1] on the same port in origin_ok; real-process pair+login succeed over loopback, evil Origin/Host refused, LAN peer gets source_not_allowed; README "Pair a phone" section |
| W4-2 | f993eea | checkpoint/W4-2 | before any migration on an existing non-empty db: VACUUM INTO `<db>.pre-v<source>.bak` (0600, skip if exists, one log line); doctor info row; CONFORMANCE updated |

## 2. Evidence

- Baseline after rebase: `VERIFY OK 624 tests (default 326 + failpoint 298)`.
- After W4-1: `VERIFY OK 632 tests (default 330 + failpoint 302)`.
- After W4-2: `VERIFY OK 637 tests (default 334 + failpoint 303)`.
- Final run on the exact tree this report is committed on: `VERIFY OK 637
  tests (default 334 + failpoint 303)` (verify ran with this file present).

## 3. Test matrix

New rows in docs/TEST_MATRIX.md, all passing: the four w4_1_* tests in
crates/hboard/tests/w4_wildcard.rs (two in-process Origin/Host matrices, two
real-process: pair CLI + loopback login + refusals, and LAN-source
source_not_allowed), the three w4_2_* tests in
crates/hboard-sqlite/tests/migrations.rs, the reworked
backup_file_created_before_migrating_non_empty_db unit in hboard-sqlite, and
doctor_reports_pre_migration_backup_as_info in h7_doctor.rs. No existing test
name was lost.

## 4. Not tested

- No real phone scanned a QR code or loaded the pairing link; the pair flow is
  proven by the CLI over loopback and by HTTP-level tests only.
- No live tailnet: the 100.64.7.7 public_url in tests is a stand-in; the
  tailnet peer path (pair_required on /login for a tailnet file-secret login)
  is covered by earlier S5 tests, not re-run against a real tailnet address.
- The LAN-source test uses the machine's primary interface address; a machine
  with only loopback would fail it (it asserts an address exists).

## 5. Decisions

- DN-33: wildcard listen accepts only 127.0.0.1, localhost and [::1] on the
  SAME port; no other host (DNS rebinding keeps the attacker's name in Host).
- DN-34: pre-migration copy is a VACUUM INTO image named after the source
  version, skipped when present, logged once; replaces the 9b793cc per-target
  fs::copy.

## 6. Deviations

- The local, unpushed 9b793cc was rebased onto origin/main (3db0967) and pushed
  before any W4 work; its content is unchanged (rebase was clean — the merge
  only added app/).
- The in-crate unit test backup_file_created_before_migrating_non_empty_db had
  its assertion changed from `pre-v2.bak` (fs::copy, per target version) to
  `pre-v1.bak` (VACUUM INTO, source version) plus mode and image checks. This
  is the W4-2 spec itself, not a weakening.
- No other assertion was changed; no test was weakened or ignored.

## 7. Next step

Owner review: `git log 3db0967..HEAD --oneline`, then the W4-1 diff in
crates/hboard/src/api/server.rs (origin_ok + wildcard_loopback_ok) and the
W4-2 diff in crates/hboard-sqlite/src/lib.rs (backup_database). First command:
`git show 6a2ac4d -- crates/hboard/src/api/server.rs`.
