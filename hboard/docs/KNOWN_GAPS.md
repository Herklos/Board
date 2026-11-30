# KNOWN GAPS — review findings, all open at start of fix plan

| # | Finding | Status | Closed by |
|---|---|---|---|
| 1 | Person-only approval boundary has no HTTP/shim-level test | closed | 1b72c57 |
| 2 | hboard grants hardcodes roles, ignores roles.yaml, stdout only | closed | 6f6cf72 |
| 3 | No login page; UI secret set as cookie by hand | closed | 4ab844c |
| 4 | Shim hand-written; replies to notifications; exits on malformed input | closed | c1d436b |
| 5 | ~40 unwrap() in store and more elsewhere | closed | 70ef4b3 |
| 6 | 11+ section-19 test names missing | closed | F2.1 |
| 7 | Skills not shipped | closed | F2.2 |
| 8 | Schedules advance flat 24h, no cron parsing | closed | F2.3 |
| 9 | Web UI HTML lives in src/api/server.rs | closed | F2.4 |
| 10 | Root README one line; no harness wiring docs | closed | F2.5 |
| 11 | M5/M6 built beyond scope; report lacked Decisions/Deviations | open (logged) | F0.3 |
| 12 | Pushed to main, prompt said master | open (logged) | F0.3 |
