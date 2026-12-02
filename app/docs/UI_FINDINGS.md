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
- **Status.** Open. Correcting the layout requires changing the HTML or styles served by `crates/hboard/src/web/pages.rs`. This was the stop condition.

```bash
bash app/scripts/e2e-ui.sh layout solo-day 160 legacy --assert-width
```

### U-003 · P2 · Pair button falls below the touch target size

- **Screen and viewport.** The daemon’s pairing confirmation page at 320 × 740 CSS px.
- **Steps.** Mint a code with the fixture CLI and open the real pairing link in the unsigned Chrome context.
- **Expected.** The button’s short side is at least 44 CSS px.
- **Actual.** **Pair** measures 40 × 21 px. It took keyboard focus with a visible browser outline.
- **Evidence.** `app/.work/z2/solo-day/pair-320x740.png` and the matching result in `app/.work/z2-solo-day.jsonl`. The harness suppresses pairing response URLs because they contain the code. The page reported no exception.
- **Status.** Open. The daemon builds this form in `crates/hboard/src/api/server.rs`.

```bash
bash app/scripts/e2e-ui.sh layout solo-day 320 pair
```

### U-004 · P2 · Server-rendered decision controls fall below the touch target size

- **Screen and viewport.** `/legacy`, solo-day, 320 × 740 CSS px.
- **Steps.** Pair, open `/legacy`, and measure the first approval’s note field and decision buttons.
- **Expected.** Each control’s short side is at least 44 px.
- **Actual.** **Approve** measures 66 × 21 px, **Decline** 60 × 21 px, and the note input 153 × 21 px.
- **Evidence.** `app/.work/z2/solo-day/legacy-320x740.png` and the matching line in `app/.work/z2-solo-day.jsonl`. The response was `200 /legacy`, with no page exception.
- **Status.** Open. The controls are emitted by `crates/hboard/src/web/pages.rs`.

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
- **Status.** Open. The daemon serves the form and response policy and checks the origin in `crates/hboard/src/api/server.rs`. This P1 requires a Rust-owned fix and stopped Order 5.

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
- **Status.** Open.

```bash
bash app/scripts/e2e-ui.sh faults
```

### U-007 · P2 · Some live arrivals exceed the five-second polling target

- **Screen and viewport.** Overnight Needs you list beside an open approval, Chrome at 1280 × 900 CSS px.
- **Steps.** Keep a decline draft open and add approvals through the live fixture’s HTTP and agent traffic.
- **Expected.** New approvals appear within 5 seconds.
- **Actual.** 10 of 16 arrivals on the replay took over 5 seconds. The measured range was 4,800–6,307 ms. The focused note and the order of retained rows survived these samples.
- **Evidence.** `app/.work/z5-live-replay.jsonl`. The sustained run ended when U-008 stopped work.
- **Status.** Open. The sample does not isolate a cause.

```bash
bash app/scripts/e2e-ui.sh live 90
```

### U-009 · P2 · Heap and DOM counters grow during a short live replay

- **Screen and viewport.** Overnight inbox beside an approval with a half-typed note, Chrome at 1280 × 900 CSS px.
- **Steps.** Run the live browser probe for 90 seconds. It files records, requests approvals and decides the prior generated approval while keeping the detail open.
- **Expected.** Heap and DOM counts stay within the 20% growth checkpoint.
- **Actual.** Across 17 iterations, Chrome’s used JavaScript heap rose from 6,320,264 to 7,877,672 bytes (+25%) and its DOM counter rose from 750 to 1,145 (+53%). No page exception occurred.
- **Evidence.** `app/.work/order-5-published-live.log` records the start, every update and the end. It did not force garbage collection, and the 20-minute run did not finish, so the numbers do not establish persistent retention.
- **Status.** Open.

```bash
bash app/scripts/e2e-ui.sh live 90
```
