# UI stress findings

## U-001 · P1 · Record heading overflow at zoom widths

- **Screen and viewport.** Exact record detail, solo-day world, 160 and 180 CSS px.
- **Steps.** Seed solo-day, pair a Chrome context, and open the first record from Board with the viewport set to 160 px or 180 px.
- **Expected.** The full heading fits by wrapping within the viewport.
- **Actual.** The long record ID extended past the viewport. The failing assertion measured a 312 px page at 160 px. An earlier 180 px sample measured 283 px.
- **Evidence.** `app/.work/z2/solo-day/record-160x400-before.png` and `app/.work/z2-record-red.jsonl`. After the fix, the page widths were 160 px and 180 px. The real detail documents and their status/assets returned 200, with no reported page exception. See `app/.work/z2-record-160-green.jsonl` and `app/.work/z2-record-180-green.jsonl`.
- **Status.** Fixed by `8c21afb`. The real-browser width assertion failed before the change and passed at both widths after it.

```bash
bash app/scripts/e2e-ui.sh layout solo-day 160 record --assert-width
bash app/scripts/e2e-ui.sh layout solo-day 180 record --assert-width
```

## For the Rust agent

### U-002 · P2 · Horizontal scroll in the server-rendered board

- **Screen and viewport.** `/legacy`, solo-day and overnight, 160 × 400 CSS px.
- **Steps.** Seed either world, pair the context, and open `/legacy` at 160 px wide.
- **Expected.** The page fits without horizontal scrolling.
- **Actual.** Chrome reports `innerWidth: 160` and `document.documentElement.scrollWidth: 172`. The affected forms come from the daemon’s server-rendered board.
- **Evidence.** `app/.work/z2/solo-day/legacy-160x400.png` and `app/.work/z2/overnight/legacy-160x400.png`. Both recorded `200 /legacy` with no page exception. See `app/.work/z2-solo-day.jsonl` and `app/.work/z2-overnight.jsonl`.
- **Status.** Closed by W9-2. Remeasured on 2026-12-02 against the main release daemon that contains `LEGACY_LAYOUT_CSS` (`overflow-wrap:anywhere`, `form{min-width:0}`, `max-width:100%`). `scrollWidth` equals the viewport at 160, 180 and 320 px on solo-day, and at 160 and 1280 px on the hostile corpus. The ui/Z tree does not contain `e857231`; this measurement used `/Users/user/Documents/dev/Perso/Board/target/release/hboard` (built 2026-12-02 12:26), not the ui/Z daemon.

```bash
bash app/scripts/e2e-ui.sh layout solo-day 160 legacy --assert-width
```

### U-003 · P2 · Pair button falls below the touch target size

- **Screen and viewport.** The daemon’s pairing confirmation page at 320 × 740 CSS px.
- **Steps.** Mint a code with the fixture CLI and open the real pairing link in the unsigned Chrome context.
- **Expected.** The button’s short side is at least 44 CSS px.
- **Actual.** **Pair** measures 40 × 21 px. It took keyboard focus with a visible browser outline.
- **Evidence.** `app/.work/z2/solo-day/pair-320x740.png` and the matching result in `app/.work/z2-solo-day.jsonl`. The harness suppresses pairing response URLs because they contain the code. The page reported no exception.
- **Status.** Fixed by W8-3. On current `main` the **Pair** button measures 44 × 44 px at 320 × 740 with touch enabled, focus-visible, not clipped (`app/.work/z6-w9-layout-320-pair.jsonl`).

```bash
bash app/scripts/e2e-ui.sh layout solo-day 320 pair
```

### U-004 · P2 · Server-rendered decision controls fall below the touch target size

- **Screen and viewport.** `/legacy`, solo-day, 320 × 740 CSS px.
- **Steps.** Pair, open `/legacy`, and measure the first approval’s note field and decision buttons.
- **Expected.** Each control’s short side is at least 44 px.
- **Actual.** **Approve** measures 66 × 21 px, **Decline** 60 × 21 px, and the note input 153 × 21 px.
- **Evidence.** `app/.work/z2/solo-day/legacy-320x740.png` and the matching line in `app/.work/z2-solo-day.jsonl`. The response was `200 /legacy`, with no page exception.
- **Status.** Fixed by W8-3. Remeasured on 2026-12-02 with the W9-2 daemon: at 320 × 740 every touched control has a short side of at least 44 px (`small` length 0), and the width overflow of U-002 is closed on the same binary.

```bash
bash app/scripts/e2e-ui.sh layout solo-day 320 legacy
```

### U-005 · P2 · Reopened and withdrawn records retain holds

- **Screen and viewport.** Overnight inbox in paired Chrome contexts at 360 and 1280 CSS px.
- **Steps.** Open the same hold on both devices, submit **Reopen** or **Withdraw item** in both contexts, and read the record and `/v1/needs-you`.
- **Expected.** The inbox makes the disposition clear after the successful action.
- **Actual.** Both callers received 200, with one recorded action per race. A reopened record was `open` and a withdrawn record was `withdrawn`. The daemon still included both targets in its holds response. The separate Release hold race cleared its hold.
- **Evidence.** `app/.work/z3-decisions.jsonl`, `app/.work/z3/reopen-hold.png`, and `app/.work/z3/withdraw-hold.png`.
- **Status.** Open. The hold rows come from the daemon. This P2 did not stop the run.

```bash
bash app/scripts/e2e-ui.sh decisions
```

### U-008 · P1 · The native Pair button cannot complete pairing

- **Screen and viewport.** The daemon’s own `/pair` confirmation form, installed Chrome, 360 × 800 CSS px with touch enabled.
- **Steps.** Start a real daemon on a clean loopback port, mint a code with `hboard pair`, navigate to its link, and click the HTML **Pair** submit button.
- **Expected.** The native form exchanges the code for a device session and navigates to `/app/`.
- **Actual.** The confirmation response has `Referrer-Policy: no-referrer`. Chrome sends `Origin: null` on the form POST. The real daemon returns `403 foreign_origin`, so the browser stays at the failure response. The earlier setup helper sent a same-origin header via Playwright’s request API and did not exercise this native navigation.
- **Evidence.** `app/.work/z6-pairing-repro.jsonl` contains the policy, origin classification and response code. `app/.work/z6/native-pairing-refused.png` shows the error. The reproduction output contains no pairing link or session cookie.
- **Status.** Fixed by W9-1 (`27a9f09`, referrer policy of the daemon pages). Re-run on current `main`: the native Pair click, the native `/login` form and the native Approve and Decline buttons on `/legacy` each return `303` with a same-origin `Origin` header and the correct redirect, in real Chrome (`app/.work/z6-sessions.jsonl`, `app/.work/z6-w9-after.log`). All four native forms were also broken before the fix — checked on the pre-fix daemon binary, each returned `403 foreign_origin` with `Origin: null` and `Referrer-Policy: no-referrer` (`app/.work/z6-w9-before.log`). The seed and session helpers now pair only through the native click (`app/scripts/native-pair.ts`), so a regression fails every check.

```bash
bash app/scripts/e2e-ui.sh sessions
```

## Additional browser findings

### U-006 · P2 · Live indicator stays on when the inbox read has failed

- **Screen and viewport.** Needs you on Chrome at 360 × 800 CSS px through the local fault proxy.
- **Steps.** Let the proxy forward real events and return a 503 for `/v1/needs-you`.
- **Expected.** While results are unavailable, the status makes the inbox failure clear.
- **Actual.** The page says **Live** beside the read error. Clearing the fault and clicking **Retry** restores the list without a reload.
- **Evidence.** `app/.work/z4/503.png` and the `503` record in `app/.work/z4-faults.jsonl`. No page exception in that record.
- **Status.** Fixed on `ui/Z`: `showLive` now also requires `inbox.ok` (`app/ui/app.contract`), so a failed inbox read shows **Reconnecting** instead of **Live** while polls succeed. Regression guard in `app/scripts/check-web.ts` (the live status must read Reconnecting during the failure and Live after Retry); `ui-verify.sh` passes. Re-run through the fault proxy: every failing read scenario (500, 502, 503, 401, expired device, source refusal, rate limit, truncated/empty/HTML bodies, disconnect, 15 s latency) shows **Reconnecting**, the healthy ones show **Live** (`app/.work/z6-faults.jsonl`).

```bash
bash app/scripts/e2e-ui.sh faults
```

### U-007 · P2 · Some live arrivals exceed the five-second polling target

- **Screen and viewport.** Overnight Needs you list beside an open approval, Chrome at 1280 × 900 CSS px.
- **Steps.** Keep a decline draft open and add approvals through the live fixture’s HTTP and agent traffic.
- **Expected.** New approvals appear within 5 seconds.
- **Actual.** 10 of 16 arrivals on the replay took over 5 seconds. The measured range was 4,800–6,307 ms. The focused note and the order of retained rows survived these samples.
- **Evidence.** `app/.work/z5-live-replay.jsonl` and the completed 20-minute run `app/.work/z6-live-20min.jsonl` (214 ticks).
- **Status.** Fixed on `ui/Z`. Foreground `pollInterval` is 3,000 ms plus at most 300 ms of jitter (`foregroundDelay` in `app/ui/polling.ts`). Failure still doubles from that base with no jitter, capped at 60 s. The hidden tab still does not run the clock (`page.visibilityState == "visible"`). The contract tick is `every(200, tickPoll)` so the 3 s gap is not quantized to a full second. Forty overnight arrivals before the change: min 4,793 ms, median 5,313 ms, max 6,331 ms, 23 over 5 s, quiet events 11/min and needs-you 0/min. After: min 786 ms, median 3,303 ms, max 3,800 ms, 0 over 5 s, quiet events 17/min and needs-you 0/min, burst (while arrivals are created) events 19/min and needs-you 19/min. Quiet event gaps 3,197–3,402 ms. Hidden-tab polling stays NOT VERIFIED: headless Chrome keeps `visibilityState` `"visible"` even in the frozen lifecycle state.

```bash
bash app/scripts/e2e-ui.sh live 90
```

### U-009 · P2 · Heap and DOM counters grow during a short live replay

- **Screen and viewport.** Overnight inbox beside an approval with a half-typed note, Chrome at 1280 × 900 CSS px.
- **Steps.** Run the live browser probe for 90 seconds. It files records, requests approvals and decides the prior generated approval while keeping the detail open.
- **Expected.** Heap and DOM counts stay within the 20% growth checkpoint.
- **Actual.** Across 17 iterations, Chrome’s used JavaScript heap rose from 6,320,264 to 7,877,672 bytes (+25%) and its DOM counter rose from 750 to 1,145 (+53%). No page exception occurred.
- **Evidence.** `app/.work/order-5-published-live.log`, the completed GC-forced 20-minute run `app/.work/z6-live-20min.jsonl`, and the bisect `app/.work/z6-retention.jsonl` (`e2e-ui.sh retention`).
- **Status.** Open as heap growth during polling. The detached-node climb does not continue once each list update has committed. A settled bisect on the overnight inbox, GC forced before every sample (`app/scripts/check-node-growth.ts`, `app/.work/z7-nodes.jsonl`):

  | Phase | CDP nodes | Live DOM | Heap |
  | --- | ---: | ---: | ---: |
  | Inbox idle, 30 s of polls, list not replaced | +0 (642) | +0 (226) | +780,080 |
  | Eight add-and-remove cycles, sampled after each | +21 on cycle 0 (642 → 663), then +0 through cycle 7 | +0 (226) | +357,932 |
  | Same eight cycles with the detail open | +0 (721) | +0 (240) | +205,120 |
  | Board idle, 20 s, board does not poll | +0 (813) | +0 (270) | +74,596 |

  Opening the detail between phases adds live nodes (226 → 240) and CDP nodes (663 → 721). That is the detail view, and the following edits do not add more. The order 6 figure of about 21 CDP nodes per change came from ten mutations that did not wait for each row to leave before the next one (`app/.work/z6-retention.jsonl`, 640 → 851). Settled, the counter plateaus.

  The list is already `for item in shown key=item.key`. Polls that do not move the event cursor do not refresh the inbox, which is why idle CDP stays flat. Exact's web host reuses a keyed row and calls `leave` → `node.remove()` when a row goes (`app/.exact/host/web-js/mount.js`, pin `ee29a95e6de578726b076038159089f1957ff538`). Keeping the same item objects in our code would not change that path, and not removing a decided row would leave stale work on screen. No `app/ui` change landed.

  Reduced screen for the runtime team, not filed. The measurement above is the real inbox, which is this pattern:

```
component Probe
  state items: string[] = ["a"]
  state n = 0
  action cycle
    n = n + 1
    items = (n % 2 == 1 ? ["a", "b"] : ["a"])
  view
    column
      button press=cycle
        text "cycle"
      for item in items key=item
        text item
```

  Framework `ee29a95e6de578726b076038159089f1957ff538`. What remains after GC is a one-time +21 CDP nodes on the first add-and-remove, then a flat counter, plus heap that keeps growing on the events poll even when the list does not change (+780 KB in 30 s of idle polls, against +75 KB in 20 s on the board, which does not poll).

```bash
bash app/scripts/e2e-ui.sh live 90
bash app/scripts/e2e-ui.sh live 1200
bash app/scripts/e2e-ui.sh retention
```

### U-010 · P2 · Aged approvals are not surfaced first in the inbox

- **Screen and viewport.** Overnight inbox, paired Chrome at 360 × 800 CSS px, five pending approvals aged by 90,000 s through `sqlite3` on the stopped daemon's temp home.
- **Steps.** `UPDATE approvals SET created_at = created_at - 90000 …` on 5 pending rows, restart, open the inbox.
- **Expected.** The reminders sort before newer approvals (order 5 wording).
- **Actual.** The wording is correct ("1 d ago" on all five, each row at least 44 px and inside the viewport), but the five aged approvals sit at ranks 21–25 of 25: the daemon returns `needs-you` newest-first and the UI preserves that order exactly (verified row-by-row against the daemon in Z3).
- **Evidence.** `app/.work/z6-aged.jsonl` (`e2e-ui.sh aged`).
- **Status.** Open. The ordering is the daemon's; the UI deliberately shows the daemon's order. Daemon-owned or a deliberate product choice.

```bash
bash app/scripts/e2e-ui.sh aged
```

### U-011 · P3 · The spent pairing code stays in browser history

- **Screen and viewport.** Pairing confirmation, real Chrome, any viewport.
- **Steps.** Pair through the native form, then read `Page.getNavigationHistory`.
- **Expected.** No secret in the URL after pairing, including history (Z6).
- **Actual.** The current URL is clean after pairing, but the history still holds the `GET /pair?code=…` entry. The code is single-use (reuse returns 403) and expires after five minutes, so the exposure is bounded.
- **Evidence.** `app/.work/z6-lifecycle.jsonl`, scenario "pair, back, bare root and cookie" (`hasSpentCodeInHistory: true`); the same run shows the code absent from the current URL, the page text, storage and the console.
- **Status.** Open. The confirmation page is served by the daemon; it could replace the history entry (`history.replaceState`) or redirect to a code-less URL after the GET. Daemon-owned.

```bash
bash app/scripts/e2e-ui.sh lifecycle
```
