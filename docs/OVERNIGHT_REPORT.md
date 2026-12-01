# OVERNIGHT REPORT — HBoard work order night run

- Start UTC: 2026-11-30T21:14:18Z. Hand-off UTC: 2026-12-01T07:40Z. Elapsed: 10 h 26 m (target was 10 h; stop condition S7 applied at the first clock check after the target, 07:14:18Z — the overrun is wall-clock time spent in context-compaction pauses, not queued work).
- HEAD at hand-off: 2efc9c613d3c6e81edaf72fcb6cfb0763b80d46c on main. 38 commits since checkpoint/start (24 queue items + progress/docs commits). Tags: checkpoint/start, checkpoint/gate-ready, checkpoint/<ID> per item, checkpoint/end.
- Last gate on this exact tree: `bash scripts/verify.sh` → `VERIFY OK 476 tests (default 247 + failpoint 229)` (re-run after this report was committed; see Evidence).

## 1. Done

| ID | Commit | Tests added | Minutes | Note |
|---|---|---|---|---|
| Q0 | e366abb | gate itself | 20 | verify.fish/sh; broken-tree proof |
| C12 | 1c2a665 | 6 | 30 | shared JSON/urlencoded extractor, 303 redirects |
| B1 | 49e0b68 | 2 | 15 | readme_commands_parse, docs_paths_exist only — 49e0b68 did NOT remove the stale "Known bug … 415" and "not built yet" blocks from README.md (review of f415694); both are removed in the post-hand-off fix commit and pinned by readme_has_no_stale_claims |
| H2 | 693c810 | 11 | 25 | limits + per-token rate bucket |
| H5 | 7bd1893 | 3 | 25 | in-tree JSON-lines logger, no secrets |
| H3 | b7e83ae | 4 (real process) | 30 | SIGTERM graceful, WAL checkpoint, .lock file |
| B7 | e586497 | 3 | 45 | 2 real concurrency bugs found and fixed |
| H1 | 0e0ac3f | crash matrix (wip/H1, ff-merged) | 55 | failpoints feature, 9 failpoints |
| B6 | e2991c4 | 5 | — | clock boundary pinned (DN-8), cron UTC (DN-7) |
| H4 | e8e4c39 | seeded invariants I1-I10 (wip/H4, ff-merged) | 40 | 200 seeds; I10 added by N4 |
| B2 | 28bc8fb | mutation suite | 30 | 500 mutations/run |
| B3 | 042e027 | 32-case catalogue | 15 | E-CFG-001..040 (039/040 added by N4) |
| H10 | df45bab | export tests | 8 | NDJSON export + manifest |
| H6 | 27e21f5 | backup/restore | 12 | VACUUM INTO, schema/integrity checks |
| H7 | 744e62a | doctor | 25 | 17 checks, exit 0/1/2 |
| B5 | f6ef05d | 3 | 20 | hboard status + /v1/status owner-only |
| H8 | 928e560 | 6 (wip/H8, ff-merged) | 35 | CSP, Origin/Host check, untrusted-text skills |
| B4 | 243d14c | 3 | 15 | full UI journey on a real daemon |
| H9 | 91230e8 | — (docs) | 8 | THREAT_MODEL.md, 16-row table |
| H11 | 90316e5 | version tests | 10 | --version with sha+schema, CHANGELOG |
| B8 | 54dfb66 | 3 | 25 | per-call token auth; list/rotate; real bug found |
| N1 | dcaf3cb | M5 pins (wip/N1, ff-merged) | 10 | rule-id reject, sentinel, judgement facts |
| N2 | 070afd1 | 5 (wip/N2, ff-merged) | 17 | after ordering, after_pending |
| N4 | 2efc9c6 | 6 (wip/N4, ff-merged) | n/a | resources/capacity/leases, migration 4, I10 |

Merged: all 24. Parked on wip/: none (all wip branches were ff-merged; the branches remain pushed for reference). Skipped: N3, B9, N10, N5, N12, B10, N8, N11, R1-R4 — not started, S7 (time) not a failure. Locked and untouched: N6, N7, N9, N13.

## 2. Evidence

- Exact gate command: `bash scripts/verify.sh`. Final run on the hand-off tree printed:
  `VERIFY OK 476 tests (default 247 + failpoint 229)` (build + cargo test --workspace, failpoint pass `cargo test -p hboard --features failpoints`, cargo fmt --check, clippy -D warnings, cargo tree dependency rules, daemon --check on examples/hboard, probe-shim.sh against a throwaway daemon, no leftover processes).
- Test totals: baseline 151 → 476 (247 default + 229 failpoint). Every item's VERIFY OK line is in the commit history and the progress table in docs/OVERNIGHT_PROGRESS.md.
- Dependency proofs (re-run inside verify): rusqlite only under hboard-sqlite; no storage crate under hboard-core; hboard-mcp has no axum/rusqlite/hboard-core.
- R1 clean-clone proof (three runs) was NOT run — skipped under S7 (it is queue item R1).

## 3. Test matrix

- docs/TEST_MATRIX.md is current; every row passes, including the N4 rows (third_step_waits_until_a_resource_is_free, resource_released_on_submit, resource_released_on_expiry, all_or_nothing_acquisition, unknown_resource_refused_by_validator, v3_database_upgrades_to_resource_leases).
- Invariant test covers I1-I10 over 200 seeds (default) — green.

## 4. Not tested

- Nothing ran against a real agent harness (Claude Code, Codex CLI), a second computer, or a live tailnet. docs/FIELD_TEST.md remains the owner's checklist; nothing tonight replaces it.
- All generated harness files (Claude Code settings/permissions, Codex TOML, .mcp.json) and all shim protocol behaviour (revisions 2024-11-05 … 2026-07-28, params._meta negotiation) were checked against official vendor documentation only; the pages and dates read are recorded in docs/DECISIONS.md. No vendor page confirmed a way to force an older handshake.
- H1 crash tests kill an in-process failpoint daemon, not a production deployment; the lock-takeover-after-SIGKILL case is covered.
- The N4 migration test constructs the v3 database in-test from the pub MIGRATIONS table rather than a static fixture file, so it cannot drift from the code (deviation from the work-order fixture wording).

## 5. Decisions

DN-1 token-bucket rate limit on the daemon clock; DN-2 sanitize after the length check; DN-3 poisoned log lock swallowed; DN-4 WAL/busy_timeout already on; DN-5 UI decide key per request vs engine key for replay; DN-6 sqlite transact serializes on the connection mutex; DN-7 cron is UTC only; DN-8 lease_expires_at == now IS expired; DN-9 db/-wal/-shm chmod 0600 at open; DN-10 N4 has no fairness queue (starvation bounded only by lease expiry; KNOWN_GAPS N4-starvation). Full text with reasons in docs/OVERNIGHT_PROGRESS.md and docs/DECISIONS.md.

## 6. Deviations

- Branch is main (the original build prompt said master; logged since the F-phase).
- M5/M6 were built in the F-phase beyond scope; logged, now pinned by N1.
- Changed assertions: b5_status/h10_export schema checks now compare against SCHEMA_VERSION instead of literal 3 (before: `== 3`; after: `== SCHEMA_VERSION`), because migration 4 (resource_leases) bumped the schema. No test was weakened: the constant is the binary's own schema.
- E-CFG-026 changed meaning (was "uses not supported", now the uses validation rules); new codes E-CFG-039/040; CONFIG_ERRORS.md updated in the same commit; every_error_code_is_documented passes.
- v3 migration fixture built in-test from MIGRATIONS[..3] instead of tests/fixtures/v3.sql (see section 4).
- Wall-clock exceeded the 10 h target because of context-compaction pauses; S7 applied at 07:40Z with the queue not dry — items were skipped, not failed.
- No new dependencies were added all night (H6 reused sha2+hex already in the lockfile, noted in docs/DEPENDENCIES.md).
- Post-hand-off review fixes (after checkpoint/end): README.md stale "Known bug … 415" and "filing … not built yet" blocks removed (B1 line above corrected), README now documents doctor/status/backup/restore/export/--version, guard test readme_has_no_stale_claims added; seeded_invariants no longer asserts a wall-clock budget (prints elapsed instead) because a 2-core box needs ~40 s for 200 seeds.

## 7. Next step

1. Owner morning check (fish): `git pull --ff-only`; `git log --oneline checkpoint/start..HEAD | wc -l` (expect 39 after this report commit); `bash scripts/verify.sh` (expect VERIFY OK 476 tests); then read this file, docs/OVERNIGHT_REPORT.md, and list docs/ for BLOCKED files (expect none).
2. Then the field test with real harnesses: docs/FIELD_TEST.md, using scripts/demo.fish and scripts/probe-shim.fish, filling docs/FIELD_NOTES.md.
3. Then, in writing, the go for the next queue item: N3 (ask/answer up the chain, experimental tools), per docs/PROMPT3.md.

## Blocked and skipped

- Blocked: none. No docs/BLOCKED_*.md files exist.
- Skipped (S7, time): N3, B9, N10, N5, N12, B10, N8, N11, R1, R2, R3, R4.
- Locked (never touched): N6, N7, N9, N13, licence/releases/CI/GitHub settings.
