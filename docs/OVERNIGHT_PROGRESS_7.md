# OVERNIGHT_PROGRESS_7 — HBoard work order 7 (find the bugs)

- Start UTC: recorded at setup commit. Base: origin/main 4bb5bd8 (UI-V8-1), found at start.
- Authorised: E1-E10 and X3 only. Rules of docs/WORK_ORDER_2.md apply. FIX-<n> commits only for P0/P1 defects reproduced by a failing test first, fix <= 60 lines outside tests. Everything else -> docs/FINDINGS_E2E.md.
- b1_readme doc set excludes docs/WORK_ORDER_7.md automatically (name contains _ORDER, DN-16 rule).
- Baseline (recorded once, never edited): see setup row below.

| UTC | ID | Commit | Minutes | Tests | Note |
|---|---|---|---|---|---|
| 2026-12-01T19:00Z | setup | 9a09b41 | 0 | 652 | WORK_ORDER_7 saved verbatim; base 4bb5bd8; baseline VERIFY OK 652 (342+310), fmt/clippy clean |
| 2026-12-01T19:20Z | E1 | 8e01ff2 | ~20 | 653 | scenario A+H end-to-end real process: file/claim/submit/verify/approve/hold/release/export/backup; per-phase event+needs-you+board counts; idempotent replay, summary_changed, already_decided |
| 2026-12-01T19:30Z | E2 | fd6f7a0 | ~10 | 656 | 10 agents x 20 records concurrent claims: no double lease, monotonic seq (seeds 7,1,2,3,42,99,123,777,2026,31337,555); kill -9 + restart: approval survives, second decide is already_decided, exactly one decide event |
| 2026-12-01T19:45Z | E3 | 62247ba | ~15 | 659 | volume scenario E via scripts/e2e.sh: needs-you p95 133ms, board 1.9ms, events 1.1ms, record 0.3ms, status 30ms, all-pages worst 8.6ms; db 13.2MB wal 8KB; no budget miss |
| 2026-12-01T20:00Z | E4 | 92be340 | ~20 | 659 | hostile input + protocol abuse on a real daemon: malformed/oversized bodies, traversal encodings in {id}/{target}, CRLF/giant headers, HTTP/1.0, HEAD/OPTIONS/override, 100 cookies, half-open, 200 idle conns, hostile titles (script/bidi/ANSI/8k unbroken), injection text; no 500/hang/secret echo; /legacy renders inert |
| 2026-12-01T20:20Z | E5 | 7f80173 | ~25 | 661 | auth matrix on a real wildcard daemon: every OWNER_ROUTES route + /pair + /v1/call x 11 credentials x 5 origins x 3 peers (loopback, loopback+XFF, LAN); exact status/code asserted per documented rule; no cell authenticated wrongly; no secret echoed |
| 2026-12-01T20:35Z | E6 | 49748557 | ~10 | 663 | pairing on a real daemon: 50 concurrent POSTs of one code -> exactly one 200, 49 refused (bad_code/rate_limited); 201 devices listed; revoked device refused on next call (403 device_expired); hostile HTML label stored verbatim, not executed in /legacy |
| 2026-12-01T20:50Z | E7 | 827c0b63 | ~15 | 667 | every historical schema v1..current upgrades with exactly one pre-vN.bak at its own version carrying the data; newer-than-binary refused with message and no backup; kill -9 leaves a stale lock that the next start recovers from; second daemon on same db exit 3 with lock message; port in use fails with a message, no panic; 10 concurrent up -> exactly one daemon (pgrep) |
| 2026-12-01T21:05Z | E8 | 35fce082 | ~20 | 672 | real shim vs real daemon: every tool x builder/reviewer (denials carry code+rule+next), malformed/empty/2MB/50-concurrent frames all answered, exit 0; CLI misuse with dead URL: exit 1/2 with a message, --json valid, doctor offline ok; F-002 logged (file exit 1 raw error) |
| 2026-12-01T21:20Z | E9 | c56f879 | ~10 | 675 | config fuzz via real `hboard validate`: 30 seeded mutations (empty/BOM/invalid-UTF-8/duplicate keys/wrong types/unknown refs/cycles/1MiB/broken yaml) over workflows+roles+daemon.yaml; every failure exit 1 with E-CFG-* and file name, no panic; doctor agrees with validate on a broken workflow; seeds 11,1,7,42,999 |
| 2026-12-01T21:35Z | E10 | e5e4786 | ~10 | 678 | SIGTERM under 30 in-flight joins: exit 0, restart keeps the committed record, event seq monotonic; SIGTERM during start terminates promptly; 20 start-stop cycles all exit 0. Clock jumps themselves: injected-clock tests in b6_clock (system clock not movable here) |
| 2026-12-01T22:40Z | X3 | aab4a96 | ~30 | 680 | report written; e2e.sh green with leak check (170183->170183); fixtures now clean up on drop (76eee42); findings F-001 (P3), F-002 (P2) |
