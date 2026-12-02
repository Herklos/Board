# HBoard work order 9 (Rust agent): native forms are refused by Chrome, plus the items work order 8 left silent

Written go for W9-1 to W9-3 only. Save as `docs/WORK_ORDER_9.md`. Progress `docs/OVERNIGHT_PROGRESS_9.md`, report `docs/OVERNIGHT_REPORT_9.md`, tags `checkpoint/start-9`, `checkpoint/W9-<n>`, `checkpoint/end-9`. Rules of work orders 2 and 7 apply. Base: current `origin/main` (`0277c16` when I wrote this). I re-ran the gate on it: `VERIFY OK 684 tests`; `bash scripts/e2e.sh` all ok. Do W9-1 first; it blocks the owner's phone test.

## W9-1 (P1, 60 min) Chrome sends `Origin: null` on the daemon's own forms

The UI agent reproduced it in a real Chrome against a real daemon (`app/docs/UI_FINDINGS.md`, branch `ui/Z`, U-008): the `/pair` confirmation page is served with `Referrer-Policy: no-referrer` (set for every daemon page in `add_security_headers`, `crates/hboard/src/api/server.rs`, and again in `crates/hboard/src/app.rs`). With that policy Chrome sends `Origin: null` on a native form POST, `origin_ok` correctly refuses it, and the click on **Pair** ends on `403 foreign_origin`. Our tests missed it because they post with an explicit `Origin` header, never through a browser. The same must be true of every native form the daemon serves: `/login`, the `/legacy` approve, decline, release, reopen, withdraw and new-item forms. So pairing a phone, and the legacy board, do not work in Chrome today.

Fix. Change the response policy of daemon-rendered HTML pages to one that lets the browser send its real `Origin` on same-origin POSTs and still sends nothing sensitive elsewhere: `Referrer-Policy: origin` (preferred: a cross-origin or same-origin request never carries a path or query, so a pairing link `/pair?code=...` cannot leak through `Referer`) or `same-origin` if you can show that no later request carries the code URL. Do **not** start accepting `Origin: null`: a cross-site attacker page with `no-referrer` sends exactly that. Keep `origin_ok` as it is. For the `/app/` bundle (its own header set in `app.rs`) the Exact app uses `fetch` and works today; apply the same value there only if a test shows it is needed, otherwise leave it and say why.

Tests, in this order:
1. First, a failing test that fails on `main`: for `/pair`, `/login`, `/legacy` and the 403 page itself, the `Referrer-Policy` header is not `no-referrer` and is one of the two accepted values.
2. A real-browser check. If the app toolchain is installed on your machine (`bash app/scripts/setup.sh` was done), run the UI agent's `bash app/scripts/e2e-ui.sh sessions` on branch `ui/Z` (it clicks the native Pair button in Chrome) before and after the fix and put both outputs in the report. If it is not installed, say so; the UI agent will run it.
3. Keep the existing `origin_ok` tests: `Origin: null`, evil origins and foreign hosts still return `403 foreign_origin`.

## W9-2 (30 min) What work order 8 did not report

Work order 8 asked for these and the report says nothing; do each or write one line saying why not:
- `needs-you` p50 is still 122 ms and p95 181 ms on my 2-core Linux machine at 5 000 pending (it was 203 and 245). It now passes the budget, but I asked for "well under 100 ms" and for a table at 500 and at 5 000 pending to show it no longer grows linearly. Print that table. If p50 is still above 60 ms at 5 000, profile where the time goes (JSON building, the `IN` query, per-row work) and say what it is. Fix only if it is under 40 lines.
- `/legacy` is 172 px wide in a 160 px viewport (U-002 of the UI findings): add `min-width: 0` and `overflow-wrap: anywhere` where the forms overflow. W8-3 did the 44 px part but not this.
- The leak check in `scripts/e2e.sh` still compares counts of all `hboard-*` entries (it printed 184 760 -> 184 760 on your machine, 1 220 -> 1 220 on mine, which proves nothing about this run). Count only entries newer than a marker file created at the start of the script, list the first ten new names on failure. Then name the three test files that leak the most and fix them if each is under 15 lines.
- 1 000 idle connections: raise the soft fd limit (only with `libc` if it is already a direct dependency; otherwise write the exact error) and run 1 000, or write down why not.

## W9-3 (10 min) Housekeeping

Delete `docs/WORK_ORDER_7.md`, `docs/FINDINGS_E2E.md`'s closed rows (keep F-001 until closed), `docs/OVERNIGHT_REPORT_7.md` and `docs/OVERNIGHT_PROGRESS_7.md` if it still exists; keep `WORK_ORDER_2.md`. Note it in `docs/DECISIONS.md` as the next DN number. Run `b1_readme`.

## Report

Per item: commit, the commands that prove it re-run on the pushed tree, the before and after output of the real-browser check (or why it was not run), the `needs-you` table, the leak count before and after. Same stop conditions as before.
