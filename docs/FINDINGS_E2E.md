# FINDINGS_E2E — work order 7 (E1-E10, X3)

Each finding: id, severity, scenario, exact repro, expected, actual, evidence, status.
Severities: P0 data loss/corruption, auth or origin bypass, wrong decision recorded, crash loop, secret in log/response. P1 wrong behaviour in normal use, hang, unbounded growth, 500 where 4xx documented. P2 misleading message / wrong status without harm / doc-behaviour mismatch. P3 polish.

| ID | Severity | Scenario | Status | Fixed in |
|---|---|---|---|---|
| F-001 | P3 | E4: 100-cookie request over raw TCP | open | — |

F-001 detail: a GET with 100 cookies (~1.4 KB Cookie header) gets the connection closed by hyper without a 4xx response line (observed status 0 in the test); the daemon stays healthy and answers the next request. No harm, no hang; noted for completeness.
| F-002 | P2 | E8: `hboard file` with a dead daemon URL | open | — |

F-002 detail: `hboard file --title t --criterion c` with HBOARD_URL pointing at a dead port exits 1 with the raw reqwest error ("tcp connect error ... Connection refused") instead of exit 2 "no daemon answers at ...; start it with: hboard up" which `status`/`pair`/`devices` print. Doc/behaviour mismatch in the failure message only; the command still fails safely. Repro: temp HOME with daemon.yaml + ui-secret (600), HBOARD_URL=http://127.0.0.1:1 hboard file --title t --criterion c; exit 1.
