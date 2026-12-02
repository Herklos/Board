# HBoard UI order 7 (UI agent): close the last UI findings

Written go for U7-1 to U7-3. Save as `app/docs/UI_ORDER_7.md`. Branch `ui/Z` if it is not merged yet, otherwise a new branch `ui/Y` from `origin/main`. Never `git push origin main`. Same rules as orders 4 to 6. Your order 6 report is accepted: I reproduced the native Pair, login and `/legacy` clicks on current main plus `ui/Z`, and U-002, U-003 and U-004 are closed on that tree (they were still open in your report because your build predates W9-2; remeasure before you claim anything about `/legacy`).

## U7-1 (20 min) Arrivals within the target (U-007)

Measured arrivals take 4.8 to 6.3 s because the poll interval is 5 s. The order 5 target was "within 5 s", the code cannot meet it. Change the foreground poll interval to 3 s with jitter of at most 300 ms, keep the exponential backoff on failure, keep the slower or paused polling when the tab is hidden (as far as the pinned runtime lets you tell; hidden-tab polling stays NOT VERIFIED in headless Chrome, say so again). Re-measure arrival times over 40 arrivals and the requests per minute before and after; the cost should be about 20 requests per minute for the two reads. Report both numbers.

## U7-2 (40 min) Inbox usable time on a throttled phone (Z9)

First load measured 3.17 to 4.31 s against the 3 s budget at 4x CPU and fast 3G, 2.4 s of it before first paint. Try, in this order, and keep only what the measurement supports (report the number after each try, revert what does not help):
1. Start the two initial reads (`/v1/status`, `/v1/needs-you`) as soon as the shell script runs, in parallel, before the router mounts (a `fetch` started in the entry script whose promise the first screen reuses).
2. Check what blocks first paint: font loading (`font-display: swap`), the stylesheet, the size of the entry chunk; lazy-load screens that the inbox does not need (Devices, New item, Record).
3. Report the bundle size gzip before and after (budget 250 KB, it is 187 KB).

If you cannot get under 3 s without changing the app runtime, say what the floor is and by how much we miss.

## U7-3 (30 min) U-009 detached node retention

You found real detached-node retention in the pinned runtime. Before leaving it as "outside `app/ui`": find which component pattern in our screens creates the detached nodes (bisect by screen: inbox only, inbox with detail, board), and whether a different pattern in our code avoids it (for example not replacing a list wholesale on each poll). If a change in our code removes the growth, make it and show the before and after DOM and heap numbers (with forced GC) over a 5-minute run on the overnight world. If not, write the minimal reproduction (a ten-line screen, the framework version, the measurement) in `app/docs/UI_FINDINGS.md` so it can be filed upstream; do not file anything yourself.

## Report

`app/docs/UI_REPORT_7.md`: the numbers asked above, findings by severity, claims check on the pushed branch with commit timestamps. Run `bash app/scripts/ui-verify.sh` before the push.
