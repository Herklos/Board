# OVERNIGHT_PROGRESS_7 — HBoard work order 7 (find the bugs)

- Start UTC: recorded at setup commit. Base: origin/main 4bb5bd8 (UI-V8-1), found at start.
- Authorised: E1-E10 and X3 only. Rules of docs/WORK_ORDER_2.md apply. FIX-<n> commits only for P0/P1 defects reproduced by a failing test first, fix <= 60 lines outside tests. Everything else -> docs/FINDINGS_E2E.md.
- b1_readme doc set excludes docs/WORK_ORDER_7.md automatically (name contains _ORDER, DN-16 rule).
- Baseline (recorded once, never edited): see setup row below.

| UTC | ID | Commit | Minutes | Tests | Note |
|---|---|---|---|---|---|
| 2026-12-01T19:00Z | setup | 9a09b41 | 0 | 652 | WORK_ORDER_7 saved verbatim; base 4bb5bd8; baseline VERIFY OK 652 (342+310), fmt/clippy clean |
| 2026-12-01T19:20Z | E1 | 8e01ff2 | ~20 | 653 | scenario A+H end-to-end real process: file/claim/submit/verify/approve/hold/release/export/backup; per-phase event+needs-you+board counts; idempotent replay, summary_changed, already_decided |
