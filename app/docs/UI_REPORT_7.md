# UI order 7 report

Branch `ui/Z` (not merged; `0bcc01c` is not an ancestor of `origin/main`). Base of the branch is still the post-W9-1 history. W9-2 (`e857231`) is on `origin/main` and is not in `ui/Z`. This order did not change `crates/`. The `/legacy` remeasure used the main release daemon that contains W9-2. Every other measurement used `Board-ui/target/release/hboard` (W9-1, built 2026-12-02 11:37) and the UI bundle from `app/scripts/build.sh`. Chrome is the installed browser through pinned Playwright Core. Each check started and stopped its own daemon on a temporary HOME.

`env -u FORCE_COLOR bash app/scripts/ui-verify.sh` prints **UI VERIFY OK 54 tests** (1 contract, 32 unit, plus the 21 the script adds). A shell that exports `FORCE_COLOR` colors bun's `32 pass` line, and the script's counter then fails before the tests do. The run with color forced off is the one recorded here. Check-web, the bundle budget and the contract test passed in both runs.

## 1 U7-1 Arrivals (U-007)

Foreground poll is 3,000 ms plus at most 300 ms of jitter. A failed poll still doubles from 3 s with no jitter, capped at 60 s. The tick is `every(200, tickPoll)`. The hidden tab still does not run that clock. Hidden-tab polling is NOT VERIFIED again: headless Chrome keeps `visibilityState` `"visible"` in the frozen lifecycle state (`e2e-ui.sh hiddentab` from order 6).

Forty overnight arrivals, same protocol, release daemon. Before is the 5 s bundle. After is the 3 s bundle.

| | min | median | max | over 5 s | missed | quiet events/min | quiet needs-you/min | burst events/min | burst needs-you/min | quiet event gap |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Before | 4,793 ms | 5,313 ms | 6,331 ms | 23 | 0 | 11 | 0 | 11 | 11 | 4,999–6,001 ms |
| After | 786 ms | 3,303 ms | 3,800 ms | 0 | 0 | 17 | 0 | 19 | 19 | 3,197–3,402 ms |

Quiet is a 45 s window with no new approvals, so needs-you stays at 0. The steady cost is the events poll, about 17/min (3.3 s average, jitter plus the 200 ms tick), not a second 20 for needs-you. Needs-you runs when the event cursor moves: 19/min during the 40-arrival burst, beside 19 events/min. Logs: `app/.work/z7-arrivals-before.jsonl`, `app/.work/z7-arrivals-after.jsonl`.

## 2 U7-2 Inbox usable time (Z9)

Throttle is unchanged: CPU 4x, latency 150 ms, down 200,000 bytes/s, up 93,750 bytes/s, cache disabled. Budget is 3 s to a usable inbox. Gzip budget is 250 KB. Order 6 on the previous bundle was crowded usable 4,309 ms (FCP 2,424) and overnight usable 3,170 ms (FCP 2,424), gzip 191,380.

| Try | Kept | Crowded FCP | Crowded usable | Overnight FCP | Overnight usable | Gzip |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 0. Order 6 bundle | no | 2,424 ms | 4,309 ms | 2,424 ms | 3,170 ms | 191,380 |
| 1. Fetch `/v1/status` and `/v1/needs-you` at the start of the entry module, and reuse those promises | the fetch, yes | 2,424 ms | 4,362 ms | 2,444 ms | 3,038 ms | 191,788 |
| 2. Same fetch from `warm.js`, a module immediately after `<meta charset>`, while the entry chunk is still downloading | yes | 3,124 ms | 3,704 ms | 2,532 ms | 3,088 ms | 192,139 |

Try 1 starts the reads when the entry module evaluates, which is just before first paint (overnight needs-you 2,368–2,821 ms, FCP 2,444, usable 3,038). Crowded usable moved by +53 ms. Treated as noise. Overnight improved by 132 ms and still missed 3 s by 38 ms.

Try 2 starts the reads at about 1.48 s. Overnight needs-you ends at 1,791 ms, before FCP at 2,532 ms, and usable is 3,088 ms. That is 50 ms worse than try 1, inside the noise of this throttle. Crowded needs-you ends at 2,924 ms and usable falls from 4,362 ms to 3,704 ms, because the large inbox body overlaps the script download. Crowded FCP gets worse (2,424 → 3,124) for the same reason: the body and the 300 KB entry share the 200 KB/s pipe. Try 2 is kept for that 657 ms usable cut. The entry module still starts the reads if `warm.js` is absent, and the guard `if (globalThis.__hboardWarm) return` stops a second fetch.

What blocks first paint, checked and not changed:

- `font-display: swap` is already set on both IBM Plex faces (`app/ui/assets/hboard-fonts.css`).
- The stylesheet is already inlined in the shell. `modulepreload` of the entry script is before that style, so the style does not delay discovering the script.
- The entry chunk is about 300 KB. Own plan code in this build: Ui 6,478 B, InboxView 3,904 B, DevicesView 3,561 B, NewItem 3,043 B, BoardView 2,538 B. Devices, New item and Board together are under 10 KB of plan code inside the Exact runtime. A computed `import()` is refused by Exact, so those screens were not split out.

Floor, without changing the Exact runtime: overnight usable about 3.04–3.09 s. With try 2 the inbox body is already in hand before first paint, and the list appears about 0.56 s after FCP. The miss against 3 s is about 90 ms, and it is the entry download plus 4x eval. Crowded usable is 3.70 s, a miss of 0.70 s, after the overlap. Gzip after the kept try is 192,139 (raw 642,315), under 250 KB.

## 3 U7-3 Detached nodes (U-009)

No `app/ui` change. The inbox list was already `for item in shown key=item.key`, and a poll that does not move the event cursor does not refresh the inbox.

Settled overnight bisect, GC before every sample (`app/.work/z7-nodes.jsonl`):

| Phase | CDP nodes | Live DOM | Heap |
| --- | ---: | ---: | ---: |
| Inbox idle, 30 s | +0 (642) | +0 (226) | +780,080 |
| Eight add-and-remove cycles, sample after each | +21 on the first cycle (642 → 663), then +0 | +0 (226) | +357,932 |
| Eight cycles with the detail open | +0 (721) | +0 (240) | +205,120 |
| Board idle, 20 s | +0 (813) | +0 (270) | +74,596 |

The order 6 "about 21 nodes per change" (640 → 851 across ten changes) did not wait for each row to leave. Once a removal has committed, further cycles do not add detached nodes. Idle polls and the board add none. Opening the detail adds the detail's own nodes (live 226 → 240, CDP 663 → 721) and then stays flat.

Heap still grows after GC while the events poll runs (+780 KB in 30 s idle) and grows much less on the board, which does not poll (+75 KB in 20 s). Reusing item objects would not change Exact's `leave` → `node.remove()` path (`app/.exact/host/web-js/mount.js`), and keeping decided rows on screen would be the wrong product. The reduced screen, the pin `ee29a95e6de578726b076038159089f1957ff538`, and this measurement are in [UI_FINDINGS.md](UI_FINDINGS.md) under U-009. Nothing was filed upstream.

## 4 `/legacy` remeasure

W9-2 is not in `ui/Z`. The remeasure used the main release daemon whose binary contains `LEGACY_LAYOUT_CSS`.

| World | Viewport | scrollWidth | Controls under 44 px |
| --- | --- | ---: | ---: |
| solo-day | 160 | 160 | 0 |
| solo-day | 180 | 180 | 0 |
| solo-day | 320 | 320 | 0 |
| hostile | 160 | 160 | 0 |
| hostile | 1280 | 1280 | 0 |

U-002, U-003 and U-004 are closed on that daemon. The order 6 report still said they were open because that build predated W9-2.

## 5 Findings

| Severity | Fixed this order | Open |
| --- | --- | --- |
| P0 | | |
| P1 | | |
| P2 | U-007. U-002, U-003, U-004 closed on the W9-2 daemon (not a ui/Z commit) | U-009 heap growth during the events poll. U-005, U-010 remain daemon-owned on this branch |
| P3 | | U-011 daemon-owned on this branch |

U-006 stays fixed (FIX-006, order 6). U-009's detached-node climb does not reproduce once updates settle. The open part is retained heap during polling, recorded and not filed.

## 6 Claims check

```bash
env -u FORCE_COLOR bash app/scripts/ui-verify.sh   # UI VERIFY OK 54 tests
```

The arrival, speed and node-growth commands are not part of `ui-verify.sh`. They were run separately, each on its own daemon:

```bash
HBOARD_BIN=target/release/hboard bun app/scripts/check-arrivals.ts
HBOARD_BIN=target/release/hboard bun app/scripts/check-speed.ts
HBOARD_BIN=target/release/hboard bun app/scripts/check-node-growth.ts
```

`/legacy` used the main release daemon instead, as section 4 says. Logs under `app/.work/` are not committed.

| Commit | Local time | Work |
| --- | --- | --- |
| `0bcc01c` | 2026-12-02T12:07:10+01:00 | Order 6 report, tip this order started from |
| `a07c2f7` | 2026-12-02T13:11:24+01:00 | 3 s poll, jitter, warm.js |
| `a03e3d1` | 2026-12-02T13:11:24+01:00 | Arrival and node-growth checks, order text |
