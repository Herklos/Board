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
