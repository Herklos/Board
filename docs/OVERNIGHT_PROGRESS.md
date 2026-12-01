# OVERNIGHT PROGRESS — HBoard work order night run

- Start UTC: 2026-11-30T21:14:18Z
- Target end UTC: 2026-12-01T07:14:18Z (start + 10 h)
- Baseline HEAD: 6e963557b528f6f5c186b205c451bcc8ead6da2f (6e96355, descendant confirmed)
- Baseline: cargo test --workspace = 151 passed / 0 failed; compiler warnings 0; cargo fmt --check clean; cargo clippy --workspace --all-targets clean (0 warnings). All four are gates.
- Disk at start: 68 GB free. origin/main was at 6e96355 (owner commit on top of C11 7effc18).
- Documents: docs/WORK_ORDER.md (verbatim), docs/PROMPT3.md (verbatim copy of the forwarded prompt 3).

| UTC | ID | Commit | Minutes | Tests | Note |
|---|---|---|---|---|---|
| 2026-11-30T21:35Z | Q0 | e366abb | 20 | 151 | verify gate green (VERIFY OK 151 tests); broken-tree proof rc=1 no VERIFY OK |
| 2026-11-30T22:05Z | C12 | 1c2a665 | 30 | 157 | UiBody extractor, 303 on form posts, 6 tests; 415 bug fixed |
| 2026-11-30T22:05Z | B1 | 49e0b68 | 15 | 159 | readme_commands_parse + docs_paths_exist; negative proof done |
| 2026-11-30T22:25Z | H2 | 693c810 | 25 | 170 | limits + rate control; 11 tests; DN-1 token bucket, DN-2 sanitize-after-limit |
| 2026-11-30T22:50Z | H5 | 7bd1893 | 25 | 173 | tracing removed; in-tree JSON-lines log.rs; logs_never_contain_secrets; DN-3 poisoned log lock, DN-4 WAL already on |
| 2026-11-30T23:20Z | H3 | b7e83ae | 30 | 175 | SIGTERM graceful shutdown + WAL checkpoint + .lock file; 4 real-process tests run 3x |
| 2026-12-01T00:05Z | B7 | e586497 | 45 | 178 | 2 real concurrency bugs found+fixed (nested_transaction race in sqlite transact; decide idempotency key replay); b7 binary 10x green |
| 2026-12-01T00:40Z | H1 | 0e0ac3f | 55 | 179+168fp | failpoints feature, 9 failpoints, crash_matrix + sigkill 3x green; VERIFY OK 347 (default+failpoint passes) |
| 2026-12-01T01:15Z | H4 | e8e4c39 | 40 | 185+174fp | seeded invariants I1-I9; 200 seeds 12.8s, 2000 seeds once 127s; fixed I2 lease-owner bug in request_approval |
| 2026-12-01T01:40Z | B2 | 28bc8fb | 30 | 187+174fp | validator mutations, 500/run, seeds 42/7/1234; fixed empty-roles + duplicate-step rules |
| 2026-12-01T01:50Z | B3 | 042e027 | 15 | 189+174fp | E-CFG codes 001-038, 32-case catalogue, doc-set equality test |
| 2026-12-01T01:58Z | H10 | df45bab | 8 | 197+182fp | NDJSON export + manifest, 0600; Store list_all_* methods |
| 2026-12-01T02:02Z | H6 | 27e21f5 | 12 | 380 | VACUUM INTO backup, restore with lock/schema/integrity checks; sha2+hex reused from lockfile (DEPENDENCIES.md noted) |
| 2026-12-01T01:11Z | H7 | 744e62a | 25 | 414 (215+199fp) | doctor 17 checks exit 0/1/2; SqliteStore::open chmods db+wal+shm 0600; orphan-seed test impossible (FK on), check kept as defense-in-depth |
| 2026-12-01T01:30Z | B5 | f6ef05d | 20 | 420 (218+202fp) | /v1/status owner-only (cookie, token 403); CLI screen/--json exit 0/2; Store::schema_version; parse_epoch in core |
| 2026-12-01T01:42Z | H8 | 928e560 | 35 | 432 (224+208fp) | wip/H8 ff-merged; full header set on every response; Origin/Host vs bound addr on all UI POSTs; skills Untrusted text; 6 new tests, 6 fixtures patched for own_addr |
| 2026-12-01T01:52Z | B4 | 243d14c | 15 | 438 (227+211fp) | full UI journey on a real daemon; / redirects to /login when logged out; script fixture inert; headers asserted |
| 2026-12-01T01:50Z | H9 | 91230e8 | 8 | 438 | THREAT_MODEL.md 16 rows; KC12 logged |
| 2026-12-01T01:58Z | H11 | 90316e5 | 10 | 443 (230+213fp) | build.rs sha/schema; --version both binaries; CHANGELOG.md; docs/RELEASE.md |
| 2026-12-01T02:05Z | B8 | 54dfb66 | 25 | 449 (233+216fp) | REAL BUG found: only join checked the token; now every /v1/call authenticates (bad_token on next call after revoke/rotate); token list/rotate added; lease of revoked token not freed at once (pinned) |
| 2026-12-01T02:04Z | N1 | dcaf3cb | 10 | n/a (465 confirmed at N2) | M5 pinned: reject cites rule id, sentinel files one item, judgement facts holder/coordinator only |
| 2026-12-01T02:21Z | N2 | 070afd1 | 17 | 465 (241+224fp) | after ordering; after_pending typed error; successors held on fail/withdraw |
| 2026-12-01T07:39Z | N4 | 2efc9c6 | n/a (wall span includes context-compaction pauses) | 476 (247+229fp) | resources.yaml + uses; all-or-nothing acquisition; migration 4; I10; 5 named tests + v3 migration test; VERIFY OK on this tree; DN-10 |

## Decisions (DN-n)

- DN-1: per-token rate limit is a token bucket on the daemon clock (rps + burst from [limits]).
- DN-2: sanitize_text runs after the length limit, so a rejected oversized payload is never mutated before rejection.
- DN-3: a poisoned log lock is swallowed (logging must never take the daemon down).
- DN-4: WAL was already enabled at SqliteStore::open; busy_timeout 5000 kept.
- DN-5: B7 — UI decide idempotency key is per-request (ui-decide:<id>:<seq>); engine-level decide_approval keeps a caller-supplied key for shim/CLI replay. Two concurrent decides on one approval: one winner, one 409 already_decided.
- DN-6: B7 — sqlite transact() serializes on the connection mutex before checking in_tx; the flag now only trips on same-thread reentrancy.
- DN-7: cron schedules are UTC only (no time zone support); documented and pinned by B6 tests.
- DN-8: lease boundary pinned: lease_expires_at == now IS expired.
- DN-9: SqliteStore::open tightens the db file and -wal/-shm to 0600 on open (tokens live in the db since C8); hboard doctor reads the on-disk mode before opening.
- DN-10: N4 has no fairness queue — oldest-first plus capacity means a holder can keep re-claiming a capacity-1 resource while later records wait; only lease expiry (lease_minutes) bounds the wait. Logged as N4-starvation in docs/KNOWN_GAPS.md.

## Blocked

- S7 hit at 2026-12-01T07:40Z (target end 07:14:18Z): queue items N3, B9, N10, N5, N12, B10, N8, N11, R1-R4 skipped, not started. No BLOCKED_*.md files: nothing failed, time ran out.

## Surprises
- B7 stress tests immediately exposed the nested_transaction race and the double-approve replay; both fixed in the same commit with failing output in the body.
