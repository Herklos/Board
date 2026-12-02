# FINDINGS_E2E — work order 7 (E1-E10, X3)

Each finding: id, severity, scenario, exact repro, expected, actual, evidence, status.
Severities: P0 data loss/corruption, auth or origin bypass, wrong decision recorded, crash loop, secret in log/response. P1 wrong behaviour in normal use, hang, unbounded growth, 500 where 4xx documented. P2 misleading message / wrong status without harm / doc-behaviour mismatch. P3 polish.

| ID | Severity | Scenario | Status | Fixed in |
|---|---|---|---|---|
| F-001 | P3 | E4: 100-cookie request over raw TCP | open | — |

F-001 detail: a GET with 100 cookies (~1.4 KB Cookie header) gets the connection closed by hyper without a 4xx response line (observed status 0 in the test); the daemon stays healthy and answers the next request. No harm, no hang; noted for completeness.
