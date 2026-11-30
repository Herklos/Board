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
