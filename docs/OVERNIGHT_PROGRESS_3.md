# OVERNIGHT_PROGRESS_3 — HBoard work order 3

- Start UTC: 2026-12-01T12:44:41Z. Baseline HEAD: d1adad9, tests 597 (312 default + 285 failpoint), VERIFY OK, fmt/clippy clean (recorded once, never edited).
- Authorised: items (1)-(5) of docs/WORK_ORDER_3.md only. Same rules as order 2: no new dependencies, no force-push, verify before every push to main, one commit per item (G1-G5 one commit each), tags checkpoint/<ID>, report in docs/OVERNIGHT_REPORT_3.md. DN numbering continues from DN-29. Locked: S6-S10, N6/N7/N9/N13 and everything not listed.
- b1_readme doc set excludes docs/WORK_ORDER_3.md (same rule as WORK_ORDER_2.md, DN-11 pattern).

| UTC | ID | Commit | Minutes | Tests | Note |
|---|---|---|---|---|---|
| 2026-12-01 13:47 | setup | a473364 | 62 | 597 | WORK_ORDER_3 stored verbatim, baseline recorded |
| 2026-12-01 13:50 | W3-1 | aefa7ff | 4 | 599 | s1_app derives expected source from HB_APP_SOURCE; dist case tested with temp HBOARD_APP_DIR |
| 2026-12-01 13:53 | W3-2 | 76ef691 | 3 | 601 | /pair + /login form posts 303 to /app/; JSON unchanged |
| 2026-12-01 14:06 | W3-3 | f4c1757 | 13 | 611 | display_url refuses wildcard hosts; doctor row; DN-30 |
| 2026-12-01 14:17 | W3-4 G1 | 3934718 | 10 | 613 | approvals expand step+record |
| 2026-12-01 14:19 | W3-4 G2 | 7986124 | 2 | 615 | created_at from request_approval event (superseded by W3-4a) |
| 2026-12-01 14:51 | W3-4 G3 | 0b10717 | 32 | 617 | record holds expand record; team/ghost omit |
| 2026-12-01 14:55 | W3-4 G4 | bfceeba | 3 | 619 | /v1/records/{id} steps in run/flow order |
| 2026-12-01 14:58 | W3-4 G5 | 8c73f87 | 3 | 623 | board/events cursors, limit+after, rejections |
| 2026-12-01 15:01 | W3-5 | 2723f9d | 4 | 623 | OVERNIGHT_REPORT_2 time log corrected |
| 2026-12-01 15:24 | W3-4a (follow-up a) | 37fff83 | 23 | 628 | approvals.created_at on the row, migration 6, no event scan; DN-31 |
| 2026-12-01 15:29 | W3-4b (follow-up b) | 18f47d4 | 4 | 630 | G1/G3 nested projections slimmed to documented keys; DN-32 |

Minutes are commit-to-commit (commit UTC times); the setup row is from the recorded start 12:44:41Z. Total item time 88 min.
