# UI order 6 report

Branch `ui/Z`, rebased on `origin/main` at `61be492`, which contains the W9-1 pairing fix (`27a9f09`). The daemon was rebuilt from that main (`cargo build --release`) and the UI bundle rebuilt (`app/scripts/build.sh`); `bash app/scripts/ui-verify.sh` prints **UI VERIFY OK 52 tests**. All checks below ran against that build in real Chrome (pinned Playwright Core from `app/.exact`), each on its own daemon with a temporary HOME, all stopped afterwards.

## 1 The pairing fix (U-008) verified, and made permanent

`bash app/scripts/e2e-ui.sh sessions` exits 0. The native Pair click, the native `/login` form and the native Approve and Decline buttons on `/legacy` each return `303` with a same-origin `Origin` header, `Referrer-Policy: origin`, and the correct redirect (`/app/`, `/app/`, `/legacy?project=default`) — `app/.work/z6-sessions.jsonl`, `app/.work/z6-w9-after.log`. **All four native forms were also broken before the fix**: on the pre-fix daemon binary each returned `403 foreign_origin` with `Origin: null` and `Referrer-Policy: no-referrer` (`app/.work/z6-w9-before.log`), so the answer to the order's question is: pair, login, and both legacy decision buttons, four of four.

Permanence: every seed and session helper now pairs through the **native click** on the daemon's Pair button (`app/scripts/native-pair.ts`, `pairForTest`), never through the request API. `check-corpus.ts` additionally pairs twelve devices through the native form with hostile device labels. A regression of W9-1 now fails every check, not just `sessions`.

Re-measurement against the new main (U-002/U-003/U-004):

| Check | Result | Finding |
| --- | --- | --- |
| Pair button, 320×740 touch | 44 × 44 px, focus visible, not clipped | U-003 closed (W8-3) |
| `/legacy` controls, 320×740 touch | every control 44 px short side (inputs 174×44, Approve 76×44, Decline 69×44, Release/Reopen/Withdraw/File ≥ 44×44) | U-004 closed (W8-3) |
| `/legacy`, 160×400 | `scrollWidth` 182 > 160, note inputs 174 px clipped | U-002 still open |
| `/legacy`, hostile/multilingual, all widths 160–1280 | `scrollWidth` 1147 (100 KB unbroken corpus string) | U-002 widened |

Evidence: `app/.work/z6-w9-layout-320-pair.jsonl`, `z6-w9-layout-320-legacy.jsonl`, `z6-w9-layout-160-legacy.jsonl`, `z6-rest-hostile.jsonl`, `z6-rest-multilingual.jsonl`.

## 2 Findings

| Severity | New this order | Fixed this order | Open |
| --- | ---: | --- | --- |
| P0 | 0 observed | | |
| P1 | | U-008 (W9-1) | |
| P2 | U-010 | U-003, U-004 (W8-3), U-006 (FIX-006) | U-002, U-005, U-007, U-009 |
| P3 | U-011 | | |

Details, steps and reproduction commands are in [UI_FINDINGS.md](UI_FINDINGS.md). Summary of the open ones:

- **U-002** (daemon `/legacy` width): 182 px page at 160/180 px viewport; 1147 px at every viewport when the corpus text is present. Owned by `crates/hboard/src/web/pages.rs`.
- **U-005** (reopened/withdrawn records keep their hold rows in the daemon's response): unchanged from order 5, daemon-owned.
- **U-007** (arrivals over 5 s): the poll interval in the code **is** 5 s (`pollInterval = 5_000` in `app/ui/polling.ts`; the 1 s tick in `app/ui/app.contract` early-returns until `nextPoll`). Measured over the full 20-minute run: min 4,800 ms, median 5,821 ms, max 6,333 ms, 141 of 214 arrivals over 5 s — one interval plus fetch time, not jitter. The 5 s target equals the interval itself: either the target should be "within one poll interval" or the interval should drop below 5 s.
- **U-009** (heap/DOM growth): confirmed real with GC forced before every sample (20 min: detail +79% heap / +691% DOM counter, inbox +96% / +515%). The bisect (`e2e-ui.sh retention`, `app/.work/z6-retention.jsonl`) shows the **live** DOM flat (0% across idle polls, filter toggles and ten add-and-decide cycles) while the CDP node counter grows ~21 nodes per inbox change: detached nodes retained by the exact runtime's DOM projection in `app/.exact` (pinned, outside UI ownership). Not fixed in `app/ui` — nothing there grows unboundedly and the retention is not reachable from the contract.
- **U-010** (new, P2): the five aged approvals show the correct "1 d ago" wording and 44 px rows but sit at ranks 21–25 of 25; the daemon returns `needs-you` newest-first and the UI preserves that order row-for-row.
- **U-011** (new, P3): the spent `GET /pair?code=…` entry stays in browser history after pairing (single-use, five-minute expiry). Daemon-owned.

## 3 Coverage table

**R** = rendered and inspected in a real paired Chrome context (no horizontal scroll, no clipped text, no control under 44 px on touch viewports, no contrast failure, no page error, keyboard order and focus recorded). **N1** = NOT RUN because the fixture has no such row. No `B` or `N2` cells remain.

| World | Screen | 160×400 | 180×400 | 320×740 | 360×800 | 390×844 | 740×320 | 800×360 | 844×390 | 768×1024 | 1280×900 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| empty | sign-in | R | R | R | R | R | R | R | R | R | R |
| empty | pair | R | R | R | R | R | R | R | R | R | R |
| empty | inbox | R | R | R | R | R | R | R | R | R | R |
| empty | approval | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 |
| empty | hold | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 |
| empty | board | R | R | R | R | R | R | R | R | R | R |
| empty | record | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 |
| empty | new | R | R | R | R | R | R | R | R | R | R |
| empty | devices | R | R | R | R | R | R | R | R | R | R |
| empty | legacy | R | R | R | R | R | R | R | R | R | R |
| solo-day | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| overnight | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| crowded | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| hostile | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| multilingual | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| many-projects | all 10 screens | R | R | R | R | R | R | R | R | R | R |
| degraded | 9 screens (no hold row in the fixture) | R | R | R | R | R | R | R | R | R | R |
| degraded | hold | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 | N1 |

The only renders with any violation are the daemon's `/legacy` page (U-002). Every app screen passes at every size in every world. Logs: `app/.work/z2-*.jsonl`, `app/.work/z6-rest-*.jsonl`, `app/.work/z6-w9-layout-*.jsonl`; screenshots under `app/.work/z2/<world>/` (not committed).

Appearance additions (Z2-rest, `e2e-ui.sh appearance`, `app/.work/z6-rest-appearance.jsonl`):

| Check | Result |
| --- | --- |
| User font size 200 % (browser font 32 px, not a viewport change) at 360 px on inbox, approval, hold | page font 32 px, `scrollWidth` 360, no horizontal scroll, no clipped heading |
| Dark mode | the bundle declares `color-scheme: light dark` but the palette has no dark variant: the page stays light and fully readable (background `rgb(245,246,244)`, all text contrast holds). Not a failure; P3 polish if a dark palette is wanted |
| Reduced motion | 0 active animations in both motion modes; the exact runtime disables its timelines under `prefers-reduced-motion` |
| Pixel contrast from real rendered pixels (screenshot sampled under each text node) on inbox, approval and hold at 360 px | all sampled text passes WCAG AA (lowest real pair 6.0:1 vs 4.5 target); the only sub-target entries had 0 changed pixels, i.e. non-rendered duplicate text nodes (`app/.work/z6-rest-pixels.jsonl`) |

## 4 Z1 gaps

`e2e-ui.sh aged` (`app/.work/z6-aged.jsonl`): five pending approvals aged by 90,000 s through `sqlite3` on the stopped daemon's temp home (5 rows changed), daemon restarted. The inbox at 360 px shows "1 d ago" on all five, every row at least 44 px on its short side and inside the horizontal viewport, but the aged rows sit at ranks 21–25 — U-010. With the note editor open and the keyboard up (focus in the rejection note), the Approve/Reject buttons are replaced by the confirmation control, so no decision button sits next to the keyboard-opening field.

## 5 Z3 and Z4 leftovers

`e2e-ui.sh decisions` (`app/.work/z6-decisions.log`): live summary replacement — a decision sent against the old summary hash gets one `409`, the new text becomes visible, and the browser never resubmits by itself; keyboard Enter repeats — exactly one send; hold release/reopen/withdraw races from two contexts — one daemon change each; after every action the inbox rows were compared one by one, order included, against the daemon's `/v1/needs-you`.

`e2e-ui.sh faults` and `faults --restart` (`app/.work/z6-faults.jsonl`, `z6-faults-restart.log`): all 15 scripted faults show a clear message with a next step and a Retry, no page errors, 3–5 relevant requests per ~2.2 s window (no storm); the daemon killed and restarted with the inbox open **recovered automatically in 16.4 s** with 11 requests in the first minute (10 of them the normal 5 s polls after backoff) — no request storm, no manual reload; offline-and-back recovered after re-navigation. The failed-approval retry was confirmed in the daemon: the approval is still pending after the 503 and gone after the retried 200.

## 6 Z5 — the 20-minute soak

`e2e-ui.sh live 1200` (`app/.work/z6-live-20min.jsonl`), overnight world, detail open with a half-typed note, list scrolled to 480 px, a second inbox-only page and a hidden tab, GC forced before every sample:

| Metric | Result |
| --- | --- |
| Ticks | 214 in 1,203 s, all arrivals observed |
| Arrival latency | min 4,800 ms, median 5,821 ms, max 6,333 ms; 141 of 214 over 5 s (U-007: one 5 s poll interval + fetch) |
| Draft, focus, scroll, row order | intact on all 214 ticks (scroll stayed 480, the focused note kept focus, retained rows kept their order) |
| Event cursor | 1,283 events observed, 0 repeated, 0 invalid, 0 gaps, non-decreasing |
| End samples (GC-forced) | detail: heap 4,780,012 → 8,555,492 B (+79%), DOM counter 712 → 5,635 (+691%); inbox-only: heap 4,025,316 → 7,886,456 B (+96%), DOM counter 640 → 3,937 (+515%) — U-009, see findings |
| Requests per minute | 22 at start and end, both pages |
| Hidden tab | NOT VERIFIED in this environment: headless Chrome keeps `visibilityState` "visible" even in the CDP frozen lifecycle state (`app/.work/z6-hiddentab.jsonl`), so the page polled normally (216 `/v1/events` requests in 20 min) and was already caught up when shown. The code gates both poll tasks on `visibilityState == "visible"` (`app/ui/app.contract`), so a real background tab stops polling; the resume poll is forced. A headed browser or a real second device is needed to verify |

## 7 Z6 — sessions and lifecycle

`e2e-ui.sh lifecycle --expiry` exits 0 (`app/.work/z6-lifecycle.jsonl`): native pair, back button, bare root; used code 403, whitespace-padded code 403 (exact code still usable), expired code 403 after the five-minute wait; seven deep links reloaded while signed in and reached through sign-in while signed out; `/legacy` 200; sign out in one tab signs out the other tab of the same device while the second device keeps working; CLI revocation of one of two devices lands the revoked one on sign-in with "Your device session has ended."; daemon restart keeps sessions; `backup`/`restore` round-trips (21 → 20 records). Cookie: `httpOnly`, `SameSite=Strict`, `path=/`, not `Secure` on plain-http loopback. No credential in the current URL, page text, localStorage/sessionStorage, console or screenshot; the spent code remains in history (U-011).

## 8 Z7 — security corpus

`e2e-ui.sh corpus` (`app/.work/z6-corpus-expanded.log`): 12 hostile strings (script tags, `img onerror`, `javascript:`/`data:` links, `</script>`, attribute markup, template text, bidi controls, zero-widths, ANSI, NUL, 100 KB unbroken, the approve-lure) placed in every field the app displays — record title/criterion/summary, hold reason, verdict note, step name, workflow, and as the device label of twelve **native** pairings: 0 cross-origin requests, 0 CSP violations, no canary execution, the corpus stays inert text, the oversized title is rejected `409 too_large`, and the page cannot be framed (Chrome reported the `frame-ancestors` refusal while the iframe stayed on the fixture origin).

## 9 Z8 forms and Z9 speed

Z8 `e2e-ui.sh forms` exits 0 (`app/.work/z8-forms.jsonl`): empty and whitespace-only submissions blocked client-side with zero requests; title 199/200 chars accepted, 201 → `409 too_large` (the daemon counts characters); criterion 8,191/8,192 bytes accepted, 8,193 → `409 too_large` (bytes); a 100 KB paste → `409 too_large`; offline submit preserves the Unicode draft, a double activation creates exactly one record, the cited ids are stored in `fields_json.cited`, and replaying the same `Idempotency-Key` after a reload returns the same record; daemon `bad_fields` 400; the submit stays reachable at 360×440 with the keyboard open.

Z9 `e2e-ui.sh speed` exits 0 (`app/.work/z9-speed.jsonl`), 4× CPU slowdown, fast 3G (150 ms latency, 200 kbit/s down), cache disabled:

| World | First contentful paint | Inbox usable (budget 3 s) | Tap to feedback (budget 100 ms) | Longest task (budget 200 ms) | Scroll | Bundle |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| crowded (500 records, 200 approvals) | 2,424 ms | 4,309 ms — miss | 13.8 ms | 81 ms | 61 frames/s, longest frame 16.8 ms | 191,380 B gzip (budget 250 KB) |
| overnight (60 records, 25 approvals) | 2,424 ms | 3,170 ms — miss by 170 ms | 9.5 ms | 80 ms | 61 frames/s, longest frame 16.8 ms | same bundle |

The usable-time miss is the throttled first load: 2.4 s of paint under 4× CPU plus the first `/v1/status` + `/v1/needs-you` round trips on the emulated 3G link. Tap feedback, long tasks and scrolling are inside budget in both worlds.

## 10 For the Rust agent

| Id | Defect | Reproduce |
| --- | --- | --- |
| U-002 | `/legacy` is 182 px wide at 160/180 px viewports and 1,147 px wide at every viewport with the hostile corpus | `bash app/scripts/e2e-ui.sh layout solo-day 160 legacy --assert-width` and `bash app/scripts/e2e-ui.sh layout hostile 360 legacy` |
| U-005 | reopened and withdrawn records keep their hold rows in `needs-you` | `bash app/scripts/e2e-ui.sh decisions` |
| U-010 | aged approvals are not surfaced first in `needs-you` (ranks 21–25 of 25) | `bash app/scripts/e2e-ui.sh aged` |
| U-011 | the spent `GET /pair?code=…` stays in browser history | `bash app/scripts/e2e-ui.sh lifecycle` |

For the exact runtime team (not Rust): U-009 — detached DOM nodes retained by the framework's projection (~21 nodes per inbox change, GC-forced), `bash app/scripts/e2e-ui.sh retention`.

## 11 Device and browser limits

Installed Chrome and pinned Playwright Core on loopback only. A physical phone, Safari/iOS, Firefox, WebKit, a screen reader, a real tailnet, real mobile networks, the physical on-screen keyboard, and the hidden-tab behavior of a headed browser remain unverified (see the Z5 table). The wildcard/tailnet pairing stage prints its NOT RUN reason as before.

## 12 Claims check

Re-run on this branch (working tree identical to the pushed commits; `app/docs` and `app/.work` do not affect them):

```bash
bash app/scripts/ui-verify.sh                 # UI VERIFY OK 52 tests
bash app/scripts/e2e-ui.sh sessions           # exit 0, four native forms 303 same-origin (U-008)
bash app/scripts/e2e-ui.sh lifecycle --expiry # exit 0, expired code 403
bash app/scripts/e2e-ui.sh decisions          # exit 0, races and row-by-row reconciliation
bash app/scripts/e2e-ui.sh faults             # exit 0, Reconnecting on every failing read (U-006)
bash app/scripts/e2e-ui.sh aged               # exit 0, U-010 recorded
bash app/scripts/e2e-ui.sh corpus             # exit 0, 0 cross-origin, 0 CSP, framing blocked
bash app/scripts/e2e-ui.sh forms              # exit 0
bash app/scripts/e2e-ui.sh speed              # exit 0
bash app/scripts/e2e-ui.sh live 1200          # exit 0, 214 ticks
bash app/scripts/e2e-ui.sh retention          # exit 0, bisect
bash app/scripts/e2e-ui.sh hiddentab          # exit 0, NOT VERIFIED note for headless
bash app/scripts/e2e-ui.sh layout overnight 844  # exit 0
```

Logs are under `app/.work/` (not committed). Commit timestamps:

| Commit | UTC | Work |
| --- | --- | --- |
| `27a9f09` | 2026-12-02T09:37:14Z (origin/main) | W9-1 pairing fix this order waited for |
| `61be492` | 2026-12-02T09:53:09Z (origin/main) | rebase base of this order |
| `70c348d` | 2026-12-02T09:43:39Z | ui/Z tip after the W9-1 rebase |
| `3706d34` | 2026-12-02T11:03:41Z | FIX-006: Reconnecting while the inbox read fails |
| `134fb25` | 2026-12-02T11:04:05Z | Order 6 checks and findings |
