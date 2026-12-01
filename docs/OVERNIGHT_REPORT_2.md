# OVERNIGHT_REPORT_2 — HBoard work order 2 (2026-12-01)

Start UTC 2026-12-01T08:15:05Z · end UTC 2026-12-01T12:20:42Z (commit time of this
report, d1adad9) · elapsed 4h05m37s
(target was 10 h; the authorised queue Q1, F3, S1–S5, X1 was exhausted, so the
run ended at T8). Final HEAD on origin/main at hand-off: `d1adad9`.
Correction (work order 3 item 5): the first version of this report stated
end 12:16:41Z / elapsed 4h01m and item minutes summing to 415; those minutes
were timebox ceilings, not measurements, and the S5 row was logged after the
stated end. The tables below now use the commits' own UTC times.
Baseline at start: 478 tests, VERIFY OK, fmt/clippy clean. Final: 597 tests
(312 default + 285 failpoint), VERIFY OK.

## 1. Done

| ID | Commit | Tests added | Minutes (measured) | Status |
|----|--------|-------------|---------|--------|
| Q1 | 8c9cc64 | 0 (baseline 478) | 4 | merged, tag checkpoint/Q1 |
| F3 | 2f5bf61 | +2 (480) | 12 | merged, tag checkpoint/F3 |
| S1 | 7b014b6 | +18 (498) | 21 | wip/S1 ff-merged, tag checkpoint/S1 |
| S2 | 6857349+3e14841 | +18 (516) | 32 | wip/S2 ff-merged, tag checkpoint/S2 |
| S3 | a4a342d | +19 (535) | 54 | wip/S3 ff-merged, tag checkpoint/S3 |
| S4 | 501db65 | +25 (560) | 53 | wip/S4 ff-merged, tag checkpoint/S4, amendment 1 applied |
| S5 | d1bb06e | +37 (597) | 35 | wip/S5 ff-merged, tag checkpoint/S5 |
| X1 | 9356008 + d1adad9 (this report) | +0 (597) | 35 | merged straight to main |

Minutes are measured between consecutive item commits (UTC commit times), so
they include each item's verify and push and sum to the 4h05m37s elapsed.

Skipped (not authorised in work order 2): S6–S10, N3, N5, N8, N10–N12, B9, B10,
N6/N7/N9/N13, R1–R4 (X1 covers R1's clean-clone part). Blocked: none.

## 2. Evidence

Clean-clone audit (X1), fresh clone of origin/main at `9356008` into
`/tmp/hboard-x1/clone`, own `target/` inside the clone, temp `HOME`,
`bash scripts/verify.sh` unmodified, three runs in a row:

```
VERIFY OK 597 tests (default 312 + failpoint 285)   (run 1, cold build)
VERIFY OK 597 tests (default 312 + failpoint 285)   (run 2)
VERIFY OK 597 tests (default 312 + failpoint 285)   (run 3)
```

One earlier clone run flaked once in `daemon_process` ("exists — a token
already exists"): pid reuse made its temp dir collide with the previous run's
database; fixed in 9356008 (see Deviations), after which all runs were clean.

20-run counts on the clone (each full test binary, 20 consecutive runs):
`h3_shutdown` failures=0 (5 tests), `s2_up` failures=0 (9), `s3_enroll`
failures=0 (8), `s5_pair` failures=0 (16). Seeded invariants:
`HBOARD_SEEDS=200 cargo test -p hboard --test invariants seeded_invariants`
→ ok, 1 passed (seeds 1–200), 15.55 s.

`scripts/probe-shim.sh` against a daemon started by `hboard up` in a temp HOME
(`listen: 127.0.0.1:17878`, `HBOARD_URL` pointed at it): 4/4 PASS (legacy
initialize answered with protocolVersion; notification got no reply;
server/discover answered; tools/list answered with 10 tools).

CLI evidence from the same temp HOME (secrets cut):

```
$ hboard up            # exit 0
HBoard 0.1.0 is running at http://127.0.0.1:17878/
log: .../.hboard/daemon.log
sign in: open the address; on this machine the secret in .../.hboard/ui-secret works
pair another device (phone, tablet): hboard pair

$ hboard enroll builder --machine evidence-box --harness none --json   # exit 0
{"kept":[],"machine":"evidence-box","project":"default","role":"builder","token":"<cut>","url":"http://127.0.0.1:17878","written":[]}

$ hboard pair --no-qr --label evidence-phone                            # exit 0
open on the other device: http://127.0.0.1:17878/pair?code=<cut>

GET /pair?code=<cut>  → 200;  POST /pair {"code":...} → {"device_id":"dev-55bab6fec7b936f7","ok":true,"token":"<cut>"}

$ hboard devices list
$ hboard devices revoke dev-55bab6f
# stdout: revoked dev-55bab6fec7b936f7; its next request is refused
# devices list then shows: dev-55bab6fec7b936f7  evidence-phone  created ...  revoked ...
```

Dependency proofs on the clone (`cargo tree`, counts of forbidden matches):
hboard-core → 0 of rusqlite|axum|tokio|reqwest at depth 1+; hboard-mcp → 0 of
axum|rusqlite|hboard-core; hboard-sqlite → rusqlite present (1).

## 3. Test matrix (per item, layer)

- Q1: none (baseline run only).
- F3: h3_shutdown.rs real-process SIGTERM/SIGINT drain (real process).
- S1: s1_app.rs — 9 tests (HTTP in-process + 2 real-process): bundle embed,
  path safety, HBOARD_APP_DIR, E-CFG-041, cache headers, /v1/status app field.
- S2: s2_up.rs — 9 tests (real process): up/attach/kill9-takeover, exit 1/3,
  daemon.addr, resolve_url order, no CARGO_MANIFEST_DIR in src.
- S3: s3_enroll.rs — 8 tests (5 real-process: enroll flows, exit 2 without
  daemon, shim probe with enrolled token, HBOARD_AUTOSTART) + hboard-mcp
  autostart unit tests (3) + migration-5 test (v4_database_upgrades...).
- S4: s4_peer.rs — 12 tests (HTTP in-process, forged-peer layer for
  8.8.8.8/tailnet; 1 real-process listen refusal) + public_url_shape_is_validated
  + device_idle_days_is_validated + h7_doctor wildcard case.
- S5: s5_pair.rs — 16 tests (HTTP in-process incl. forged peers and 20-way
  concurrent pair; 2 real-process: devices.db 0600 at daemon start, CLI
  pair --qr/--no-qr with a fake qrencode + devices list/revoke round trip);
  hboard-sqlite devices_schema.rs — 4 (schema v1 fresh/legacy/newer/atomic
  consume); config_errors.rs device_idle_days case; h5_logging.rs extended with
  pair-code/device-token/"code=" canaries.
- X1: clean-clone verifies + 20× runs + seeds 1–200 (above).

## 4. Not tested

- No real phone, tablet or browser opened /pair; pairing was exercised over
  HTTP with curl/reqwest only. No real `qrencode` (tests use a fake script on
  PATH; the QR path itself is untested visually).
- No real tailnet and no non-loopback interface: peer checks were exercised by
  injecting `ConnectInfo` in router-level tests (forged 8.8.8.8, 100.64.9.9,
  127.0.0.5); nothing was ever bound off loopback.
- No real agent harness (Claude Code / Codex CLI) connected; the shim was
  probed with scripted JSON-RPC only. docs/FIELD_TEST.md remains the owner's.
- The seeded invariant test asserts no wall-clock bound (per the review fix);
  seeds 1–200 ran in 15.55 s here.
- h3_shutdown passed 20/20 on this 10-core box; the reviewer's 2-core flake
  (F3) is guarded by the pre-bind signal-handler registration, not reproduced
  here (no taskset on macOS).

## 5. Decisions (DN-11..DN-29, full text in docs/DECISIONS.md)

- DN-11: b1_readme excludes docs/WORK_ORDER_2.md (saved verbatim).
- DN-12: F3's new test is a regression guard; the fix removes the race window
  by construction (handlers created before bind).
- DN-14..16 (S2): daemon.addr trusted only if it answers; b1 exclusion widened
  to `*_ORDER*.md` for the UI agent's docs/UI_AGENT_ORDER.md.
- DN-17..20 (S3): soft-revoke via migration 5; harness file names; token CLI
  prints unchanged lines in both paths; shim autostart loopback-only.
- DN-21..24 (S4): gate order peer → role token → cookie; dedicated login
  limiter; public_url host+port with normalised default ports; forged-peer
  tests via a test-only ConnectInfo layer.
- DN-25: file UI secret loopback-only; tailnet peer gets 403 pair_required;
  /login mints a device session (cookie never carries the file secret).
- DN-26: QR link piped to qrencode stdin, never argv; public_url host
  preferred for the link.
- DN-27: bad /pair shares the login limiter; concurrent pairs: one winner.
- DN-28: synchronous in-memory active-device set + one store lookup on miss,
  so revoked = 403 device_expired on cookie and Bearer, before/after restart.
- DN-29: devices.db is a separate hash-only store (own schema v1, 0600),
  excluded from backup/export; doctor checks it.

## 6. Deviations

- S4 amendment: b5_status, c8_projects, daemon_process, f1_login got Cookie
  headers on bare calls (changed inputs only, no assertion changes); h7_doctor
  wildcard-listen case got stricter (Fail + exit 2 without the flag).
- S5: h7_doctor's make_home now creates devices.db (test input only, like the
  ui-secret it already created). app/README.md: one sentence reworded per the
  UI-agent coordination (the UI agent may only append its own section).
- X1/9356008: daemon_process.rs temp_dir now remove_dir_all's first (the only
  test helper that did not); found by a one-off clean-clone flake, no assertion
  changed.
- s5_pair's concurrency test counts 403 bad_code and 429 rate_limited as
  losers (the shared limiter trips after 5 failures) — both refuse the pair.
- No error message renamed, no test ignored, no assertion weakened.

## 7. Next step

1. Owner's field test with real harnesses: docs/FIELD_TEST.md (two machines,
   Claude Code + Codex CLI over the tailnet) — still the owner's, nothing in
   this run replaces it.
2. Review S5's pairing UX on a real phone (the QR rendering is untested).
3. Then the locked queue (S6–S10, N3, N5, N8, N10–N12, B9, B10) needs a written
   go per item.

## Time log

UTC times are the commits' own committer times (`git log --format=%cI`), not
estimates; the earlier version of this table mixed in timebox ceilings and had
S5 after the stated end — corrected per work order 3 item 5.

| UTC | Event |
|-----|-------|
| 08:15:05Z | start, baseline 478 (recorded before Q1) |
| 08:19:07Z | Q1 done (8c9cc64) |
| 08:30:59Z | F3 done (2f5bf61, 480) |
| 08:51:45Z | S1 done (7b014b6, 498) |
| 09:24:00Z | S2 done (6857349+3e14841, 516) |
| 10:18:12Z | S3 done (a4a342d, 535) |
| 11:10:51Z | S4 done (501db65, 560) |
| 11:45:58Z | S5 done (d1bb06e, 597) |
| 12:00:54Z | X1 flake fix (9356008) |
| 12:20:42Z | X1 report (d1adad9), end |

## Blocked list

None. No docs/BLOCKED_*.md exists.

## Claims check

Every claim below was verified against git or the files, commands run in the
transcript of this session (kept out of backticks here because the B1 doc
check treats backticked words ending in .md as paths):

- "S5 added store/devices.rs, sqlite devices.rs, s5_pair.rs, devices_schema.rs" — git show --stat d1bb06e lists all four as created.
- "README documents hboard pair / hboard devices / device_idle_days" — grep on README.md matches 5 lines in section 5.
- "THREAT_MODEL has rows 17–19" — grep for the row markers on docs/THREAT_MODEL.md returns 3.
- "CONFORMANCE.md has an S5 row" — grep for "S5 device sessions" on docs/CONFORMANCE.md returns 1.
- "TEST_MATRIX has 19 new S5 rows" — the appended block: 16 s5_pair rows + devices_schema + device_idle_days_is_validated + the h5_logging canary row; the grep count for the three file names is 18 plus the h5_logging.rs row = 19.
- "daemon_process temp_dir clears first (9356008)" — git show 9356008 on crates/hboard/tests/daemon_process.rs shows the remove_dir_all addition, 3 insertions, 1 file.
- "Three VERIFY OK lines at 9356008" — tail of /tmp/hboard-x1/v1.log, v2.log, v3.log each show VERIFY OK 597 tests (default 312 + failpoint 285).
- "20-run counts all zero failures" — the stress loops printed failures=0 for h3_shutdown, s2_up, s3_enroll, s5_pair; per-run logs in /tmp/hboard-x1/r-*.log all exited 0.
- "probe-shim 4/4 PASS vs the hboard up daemon" — transcript above, four PASS lines.
- "cargo tree proofs 0/0/1" — forbidden-match counts printed from the clone: hboard-core 0, hboard-mcp 0, hboard-sqlite rusqlite present.
- "seeds 1–200 pass" — /tmp/hboard-x1/seeds.log shows test result ok, 1 passed, 15.55 s.
