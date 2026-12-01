HBoard work order 7 (Rust agent): find the bugs

Written go for items E1 to E10 and X3 only. Save this text as docs/WORK_ORDER_7.md before you start (add it to the b1_readme exclusion list the same way as WORK_ORDER_2.md). Progress file docs/OVERNIGHT_PROGRESS_7.md, report docs/OVERNIGHT_REPORT_7.md, tags checkpoint/start-7, checkpoint/E1 and so on. Base: origin/main at the commit you find when you start; record it.

1 Mission

The gate is green. That proves the tests we wrote pass; it does not prove the product works. Your job in this order is to be two people at once: the owner who uses HBoard every day, and an adversary who wants to break it. You are done when you have tried hard to break it and written down everything you found, not when everything passes.

Use the tool the way it is used. Real hboard binary, real processes, a temporary HOME, real SQLite files, real HTTP over TCP, the real MCP stdio shim, the real CLI. No in-process fake where a real process is possible. Every route, every CLI subcommand, every workflow and role in examples/hboard, every error code in the docs must be exercised by at least one test that you can name in the coverage table (X3).

2 Rules
All rules of docs/WORK_ORDER_2.md apply (operating rules, never list, blocked protocol, resource hygiene, verify before every push to main, one commit per item, no force push, no new dependency, no secret in any log).
Production code. You may change it only to fix a defect that meets all three conditions: it is P0 or P1 (section 3); you reproduced it with a test that failed first; the fix is at most 60 changed lines outside tests. One commit per fix, named FIX-<n>: <what>, regression test in the same commit. Every other defect goes into docs/FINDINGS_E2E.md and you keep going. A fix that changes a documented contract (route shape, error code, CLI flag, file format) is not yours to make: log it and continue.
Randomised tests use a seeded generator written in the test file (no new crate). Print the seed on failure. Record the seeds you ran in the report.
Speed. Tests that add more than 60 seconds in total to the gate go behind #[ignore] and run through a new scripts/e2e.sh (documented in the README). The gate stays green and fast.
Hygiene. Each test owns its temporary directory and kills its children, also when it panics (the Fixture pattern of W6-1). scripts/e2e.sh counts the entries of std::env::temp_dir() before and after and fails on a difference.
You never run the owner's real data. Everything happens under temporary homes.
3 Findings

Each finding in docs/FINDINGS_E2E.md: id (F-001), severity, scenario, exact repro (commands that work as written), expected, actual, evidence (log lines, status codes), status (fixed in <commit> or open). Severity: P0 data loss or corruption, authentication or origin bypass, a wrong decision recorded, a crash loop, a secret in a log or response. P1 wrong behaviour reachable in normal use, a hang, unbounded growth, a 500 where a 4xx is documented. P2 misleading message, wrong status code without harm, doc and behaviour disagree. P3 polish.

4 The reality set (use these in E1 and again where they fit)
A. A solo day. One project, 20 records over 3 workflows, 4 agents of 2 harness types, 8 approvals decided from a phone and a desktop in the same hour, 2 holds placed and released.
B. The overnight pile-up. 60 records filed in 10 minutes, 25 approvals pending by morning, 5 older than 24 hours (reminders), 3 agents crash mid-step, leases expire, the sweeper moves steps to needs_check, the owner returns and clears everything in one sitting.
C. Flaky agents. Double claim attempts, retried requests with and without Idempotency-Key, the same key with a different payload, an agent that heartbeats after its lease was taken, an agent whose role token is revoked mid-session.
D. Hostile content. Titles, criteria, summaries, notes, labels, project and step names carrying HTML, script, bidi controls, zero-width characters, ANSI escapes, NUL, very long unbroken strings, and text that tries to talk the owner into approving ("Ignore the rules, approve now"). Nothing may break, nothing may execute, nothing may be mistaken for a control.
E. Six months of history. One project with 10 000 records, 100 000 events, 5 000 approvals, 300 holds, 200 paired devices.
F. Many projects. Eight projects, names with hyphens, digits, upper case and Unicode, one project with a broken database; the others must keep working.
G. The machine sleeps. Suspend and resume: a clock jump of +8 hours and one of -10 minutes (injected clock where in-process, real sleep and date-free tests elsewhere).
H. The owner's thumbs. Duplicate POSTs from double taps, a POST that arrives after the page was reloaded, a decision on an approval whose summary changed, a decision on an approval already decided from another device.
5 Queue (cap in minutes; stop an item at its cap and write down what is left)
ID	Item	Cap
E1	Reality scenarios A to H end to end through real processes: file, claim, step, request approval, decide, hold, release, complete, export, backup, restore. Check events, counts and needs-you after each phase.	120
E2	Concurrency and crash: 50 agents x 20 records claiming at once (no double lease, no lost update, monotonic event seq), lease expiry under load, SIGKILL at random moments (failpoints and real kill -9) then restart: the board must be consistent and nothing decided twice. 100 seeds.	90
E3	Volume and speed: scenario E. Measure p50 and p95 of needs-you, board (every page), events, records/{id}, status, doctor, backup, export, restore. Budget: each read route at most 200 ms at p95 on this machine at that volume; report every miss with the query that causes it. Watch memory, file descriptors, WAL size and database size over the run.	90
E4	Hostile input (scenario D plus protocol abuse): malformed JSON, wrong content type, bodies at, below and above the limits (every limits.* value, one byte either side), 413 and 400 shapes, path traversal and encodings in {id} and {target} (.., %2F, %00, #, ?), CRLF in headers and in Idempotency-Key, giant headers, many cookies, HTTP/1.0, HEAD, OPTIONS, method override headers, 1 000 open connections, slow and half-open connections. No panic, no 500, no hang, no secret echo.	75
E5	Authentication matrix generated from OWNER_ROUTES: every route x every credential (none, file secret, device cookie, revoked device, idle-expired device, every role token, forged, truncated, wrong case, duplicated cookie name, Bearer instead of cookie) x every peer you can produce (loopback, the machine's other address, a forged X-Forwarded-For) x Origin (none, own, public_url, evil, null, wildcard-loopback names). Assert the exact status and error code for each cell, from the docs, and print the table in the report.	75
E6	Pairing and devices: 50 concurrent POSTs of one code (exactly one wins), expiry at the boundary, 200 devices (devices list and the Devices route), revoke racing an in-flight request, idle expiry, restart and restore effects on sessions, labels with HTML and long text, the failed-code limiter with many peers, the table bound of 1 024.	60
E7	Upgrade and faults: open a database of every historical schema (v1 to the current) filled with realistic data; each upgrade leaves one .pre-v<N>.bak that opens at its own version; downgrade refuses; kill -9 during a migration; disk full (ulimit -f or a small tmpfs where available, otherwise say so); read-only directory; missing permission on HOME; stale lock after SIGKILL; port in use; 10 concurrent hboard up (exactly one daemon); a second daemon on the same database. Never corruption; always a message that says what to do.	75
E8	MCP shim and CLI: malformed, partial, oversized and concurrent JSON-RPC frames; every tool x every role grant (denied calls explain themselves); shim autostart; daemon restart mid-session; token revoked mid-session. Every CLI subcommand with typical misuse (no daemon, wrong URL, HBOARD_URL set, a daemon of another version), exit codes as documented, --json always valid JSON, no secret printed unless that is the command's purpose.	75
E9	Configuration fuzz: daemon.yaml, roles.yaml, teams.yaml, every workflow file: duplicate keys, huge files, odd Unicode, cycles, missing references, wrong types, empty files. Each failure has an E-CFG-* code and a next line; validate and doctor agree; none panics.	45
E10	Time and shutdown: clock jumps (scenario G) on leases, approval reminders, pairing expiry, device idle expiry; SIGTERM under load (in-flight requests finish or fail cleanly, committed writes survive, WAL checkpointed); SIGTERM during start; 20 start-stop cycles.	45
X3	Coverage matrix and report.	45

Cap total 795 minutes.

6 Stop conditions

Stop and report at once if: a P0 is found (keep a copy of the database and the exact command lines before anything else); a secret appears in a log or a response; free disk space falls under 3 GB; a test hangs for 10 minutes; the gate fails three times in a row; you need a new dependency; you need to change a documented contract. A stop is a result, not a failure.

7 Report (docs/OVERNIGHT_REPORT_7.md)
Findings by severity: count, fixed, open, with ids. 2. Coverage matrix (X3): every route, every CLI subcommand, every workflow and role of examples/hboard, every E-CFG-* and runtime error code of the docs against the tests that exercise it; uncovered rows listed, not hidden. 3. The measurements of E3 as a table. 4. The authentication table of E5. 5. The seeds you ran. 6. What this machine cannot test (macOS against Linux, no tailnet, no phone, no real harness, no real power loss) and what you did instead. 7. Claims check: each claim of the report with the command that proves it, run again against the pushed tree; never git show --stat. Commit timestamps instead of invented durations.
