# KNOWN GAPS — review findings, all open at start of fix plan

| # | Finding | Status | Closed by |
|---|---|---|---|
| 1 | Person-only approval boundary has no HTTP/shim-level test | closed | 1b72c57 |
| 2 | hboard grants hardcodes roles, ignores roles.yaml, stdout only | closed | 41703aa |
| 3 | No login page; UI secret set as cookie by hand | closed | 4ab844c |
| 4 | Shim hand-written; replies to notifications; exits on malformed input | closed | c1d436b |
| 5 | ~40 unwrap() in store and more elsewhere | closed | 70ef4b3 |
| 6 | 11+ section-19 test names missing | closed | 74013c7 |
| 7 | Skills not shipped | closed | 7cd2f6d |
| 8 | Schedules advance flat 24h, no cron parsing | closed | 5879cb5 |
| 9 | Web UI HTML lives in crates/hboard/src/api/server.rs | closed | a7761df |
| 10 | Root README one line; no harness wiring docs | closed | 08596e0 |
| 11 | M5/M6 built beyond scope; report lacked Decisions/Deviations | open (logged) | 53c678a |
| 12 | Pushed to main, prompt said master | open (logged) | 53c678a |

## Phase C additions (prompt 3)

| # | Finding | Status | Closed by |
|---|---|---|---|
| K8-land | A land entry only sets the run to awaiting_landing and writes landing_requested; proof on the exact tree and conflict reopening are N5, not built | open (deferred to N5) | 2f617ec (partial, C7) |

| KC0 | verify wrote before validating; claim offered blocked steps (B1/B2) | closed | c3d4272 |
| KC1 | no schema migrations | closed | 002e2b4 |
| KC2 | multi-write moves not atomic | closed | 2640342 |
| KC3 | daemon did not load the project's .hboard/ | closed | 7761085 |
| KC4 | runs not pinned to the workflow snapshot; schedules advanced flat 24h | closed | 225a7d3 |
| KC5 | guards/loops/independence not per design (D4-D7) | closed | f846323 |
| KC6 | validator lacked the rules the engine relies on | closed | 2f617ec |
| KC7 | gate/file/land entries did not execute | closed | 499377c |
| KC8 | one daemon hosted only the first project | closed | 9d8c77f |
| KC9 | needs-you did not show holds/gate approvals/needs_check/waiting spec | closed | a0fcb7e |
| KC10 | no real-process test; listen could not take port 0 | closed | this commit (C10) |
| KC11 | no way to file an item outside tests (no API endpoint, no UI form, no CLI) | closed | this commit (C11) |
| KC12 | no engine-level test that hostile item/evidence text is stored verbatim and changes nothing (H8 covers escaping + skills only) | open | owner may schedule with N-phase work |
| N4-starvation | with a capacity-1 resource and oldest-first queuing there is no fairness guarantee: a long-running holder can keep re-claiming while later records wait indefinitely (no wait queue, no preemption; only lease expiry bounds the wait) | open, accepted for N4 | N4 commit; see docs/DECISIONS.md N4 entry |
| F-001 | a request carrying about 100 cookies is closed by the server without any 4xx status line (P3; found by the end-to-end round, work order 7) | open | owner may schedule |
