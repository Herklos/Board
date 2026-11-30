# KNOWN GAPS — review findings, all open at start of fix plan

| # | Finding | Status | Closed by |
|---|---|---|---|
| 1 | Person-only approval boundary has no HTTP/shim-level test | open | F1.1 |
| 2 | hboard grants hardcodes roles, ignores roles.yaml, stdout only | open | F1.2 |
| 3 | No login page; UI secret set as cookie by hand | open | F1.3 |
| 4 | Shim hand-written; replies to notifications; exits on malformed input | open | F1.4 |
| 5 | ~40 unwrap() in store and more elsewhere | open | F1.5 |
| 6 | 11+ section-19 test names missing | open | F2.1 |
| 7 | Skills not shipped | open | F2.2 |
| 8 | Schedules advance flat 24h, no cron parsing | open | F2.3 |
| 9 | Web UI HTML lives in src/api/server.rs | open | F2.4 |
| 10 | Root README one line; no harness wiring docs | open | F2.5 |
| 11 | M5/M6 built beyond scope; report lacked Decisions/Deviations | open (logged) | F0.3 |
| 12 | Pushed to main, prompt said master | open (logged) | F0.3 |
