# UI order 5 report

The local `ui/Z` branch was rebased onto the requested `da9d324` on 2026-12-02. The full continuation text arrived after the first Z3–Z6 probes had started. Those probes are included below. Z2-rest and Z1-gaps did not run before a native Chrome pairing failure triggered the P1 stop rule.

## Findings

| Severity | New | Fixed this order | Open |
| --- | ---: | --- | --- |
| P0 | 0 observed | | |
| P1 | 1 | | U-008 |
| P2 | 4 | | U-005, U-006, U-007, U-009 |
| P3 | 0 observed | | |

On the daemon’s own pairing page, clicking **Pair** sends `Origin: null` and returns `403 foreign_origin`. U-008 stops a normal device onboarding flow. The [findings and Rust reproduction commands](UI_FINDINGS.md) contain the response, route and screenshot. U-005 is a daemon P2 and did not stop the work. U-001 remains fixed. U-002 through U-004 are tracked by the Rust work order.

## Commit timestamps

| Commit | UTC | Work |
| --- | --- | --- |
| `c5d4332` | 2026-12-02T07:20:29Z | Tip after rebasing the published Order 4 work |
| `1debf0c` | 2026-12-02T07:26:16Z | Saved the exact continuation |
| `5158055` | 2026-12-02T07:27:59Z | Added the real-browser probes and pairing reproduction |
| `36938b8` | 2026-12-02T07:29:01Z | Recorded the P1 stop and partial coverage |
| `e7bf3e5` | 2026-12-02T07:29:01Z | Preserved the previous published tip as an ancestor of the rebased branch |

## Stages

| Stage | What ran | Remaining |
| --- | --- | --- |
| Z2-rest | The matrix below carries over the 248 prior Chrome renders | The remaining viewports, 200% browser font size, dark mode and reduced-motion checks, and pixel contrast sampling were blocked by U-008 |
| Z1 gaps | Confirmed `sqlite3` is installed. Order 4 already reproduced the invalid eighth project refusing startup with `E-CFG-010`. That refusal is the accepted outcome. | Aging five approval rows, 360 px reminder order and touch checks, and removing optional stored fields were blocked by U-008 |
| Z3 | Paired Approve and Reject races, one daemon decision each, plain-language conflict on the other device, repeated activation after reload, Unicode at 16 KiB, real stale-hash refusal, and Release/Reopen/Withdraw races | Live summary replacement, separate keyboard Enter repeat and a full row-by-row inbox reconciliation did not run |
| Z4 | 3 and 15 second response delays, broken stream, truncated JSON, empty or HTML 200, wrong Content-Type with valid JSON, 500/502/503, 401, device expiry, source refusal, 429 with Retry-After, a failed write with explicit retry, and offline navigation | Daemon restart with the page open, automatic recovery on connectivity return and a full minute of request-rate sampling were blocked by U-008 |
| Z5 | Partial real traffic measurements below | The 20-minute run, hidden-tab checks, nonzero scroll test and end measurements were blocked by U-008 |
| Z6 | Native pairing form, twice | Later pairing cases, desktop and phone sign-in, cookie and storage inspection, deep links, restart and restore were blocked by U-008 |
| Z7 | NOT RUN: blocked by U-008 | Full corpus and browser security assertions |
| Z8 | NOT RUN: blocked by U-008 | Form boundaries and offline submissions |
| Z9 | NOT RUN: blocked by U-008 | Throttled timing and responsiveness |

Z4 kept the successful read and write paths attached to the real daemon. Most failed reads surfaced **Retry** and recovered on an explicit click. The valid JSON with an incorrect Content-Type was rendered. An offline top-level navigation recovered after online navigation. Some fault windows recorded four relevant requests over roughly 2.2–2.4 seconds, so they do not establish sustained request rates. Logs are at `app/.work/z3-decisions.jsonl`, `app/.work/z4-faults.jsonl`, and `app/.work/z6-pairing-repro.jsonl`.

## Screen and viewport coverage

**R** means recorded in Order 4. **N1** means NOT RUN because the empty world had no matching row. **B** means NOT RUN because the P1 pairing stop prevented the requested continuation. There were 522 previously stopped cells and 30 empty-fixture cells, for 552 without a recorded render.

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
| solo-day | sign-in | R | R | R | R | R | R | R | R | R | R |
| solo-day | pair | R | R | R | R | R | R | R | R | R | R |
| solo-day | inbox | R | R | R | R | R | R | R | R | R | R |
| solo-day | approval | R | R | R | R | R | R | R | R | R | R |
| solo-day | hold | R | R | R | R | R | R | R | R | R | R |
| solo-day | board | R | R | R | R | R | R | R | R | R | R |
| solo-day | record | R | R | R | R | R | R | R | R | R | R |
| solo-day | new | R | R | R | R | R | R | R | R | R | R |
| solo-day | devices | R | R | R | R | R | R | R | R | R | R |
| solo-day | legacy | R | R | R | R | R | R | R | R | R | R |
| overnight | sign-in | R | R | R | R | R | R | R | R | B | B |
| overnight | pair | R | R | R | R | R | R | R | R | B | B |
| overnight | inbox | R | R | R | R | R | R | R | R | B | B |
| overnight | approval | R | R | R | R | R | R | R | R | B | B |
| overnight | hold | R | R | R | R | R | R | R | R | B | B |
| overnight | board | R | R | R | R | R | R | R | R | B | B |
| overnight | record | R | R | R | R | R | R | R | R | B | B |
| overnight | new | R | R | R | R | R | R | R | R | B | B |
| overnight | devices | R | R | R | R | R | R | R | B | B | B |
| overnight | legacy | R | R | R | R | R | R | R | B | B | B |
| crowded | sign-in | B | B | B | B | B | B | B | B | B | B |
| crowded | pair | B | B | B | B | B | B | B | B | B | B |
| crowded | inbox | B | B | B | B | B | B | B | B | B | B |
| crowded | approval | B | B | B | B | B | B | B | B | B | B |
| crowded | hold | B | B | B | B | B | B | B | B | B | B |
| crowded | board | B | B | B | B | B | B | B | B | B | B |
| crowded | record | B | B | B | B | B | B | B | B | B | B |
| crowded | new | B | B | B | B | B | B | B | B | B | B |
| crowded | devices | B | B | B | B | B | B | B | B | B | B |
| crowded | legacy | B | B | B | B | B | B | B | B | B | B |
| hostile | sign-in | B | B | B | B | B | B | B | B | B | B |
| hostile | pair | B | B | B | B | B | B | B | B | B | B |
| hostile | inbox | B | B | B | B | B | B | B | B | B | B |
| hostile | approval | B | B | B | B | B | B | B | B | B | B |
| hostile | hold | B | B | B | B | B | B | B | B | B | B |
| hostile | board | B | B | B | B | B | B | B | B | B | B |
| hostile | record | B | B | B | B | B | B | B | B | B | B |
| hostile | new | B | B | B | B | B | B | B | B | B | B |
| hostile | devices | B | B | B | B | B | B | B | B | B | B |
| hostile | legacy | B | B | B | B | B | B | B | B | B | B |
| multilingual | sign-in | B | B | B | B | B | B | B | B | B | B |
| multilingual | pair | B | B | B | B | B | B | B | B | B | B |
| multilingual | inbox | B | B | B | B | B | B | B | B | B | B |
| multilingual | approval | B | B | B | B | B | B | B | B | B | B |
| multilingual | hold | B | B | B | B | B | B | B | B | B | B |
| multilingual | board | B | B | B | B | B | B | B | B | B | B |
| multilingual | record | B | B | B | B | B | B | B | B | B | B |
| multilingual | new | B | B | B | B | B | B | B | B | B | B |
| multilingual | devices | B | B | B | B | B | B | B | B | B | B |
| multilingual | legacy | B | B | B | B | B | B | B | B | B | B |
| many-projects | sign-in | B | B | B | B | B | B | B | B | B | B |
| many-projects | pair | B | B | B | B | B | B | B | B | B | B |
| many-projects | inbox | B | B | B | B | B | B | B | B | B | B |
| many-projects | approval | B | B | B | B | B | B | B | B | B | B |
| many-projects | hold | B | B | B | B | B | B | B | B | B | B |
| many-projects | board | B | B | B | B | B | B | B | B | B | B |
| many-projects | record | B | B | B | B | B | B | B | B | B | B |
| many-projects | new | B | B | B | B | B | B | B | B | B | B |
| many-projects | devices | B | B | B | B | B | B | B | B | B | B |
| many-projects | legacy | B | B | B | B | B | B | B | B | B | B |
| degraded | sign-in | B | B | B | B | B | B | B | B | B | B |
| degraded | pair | B | B | B | B | B | B | B | B | B | B |
| degraded | inbox | B | B | B | B | B | B | B | B | B | B |
| degraded | approval | B | B | B | B | B | B | B | B | B | B |
| degraded | hold | B | B | B | B | B | B | B | B | B | B |
| degraded | board | B | B | B | B | B | B | B | B | B | B |
| degraded | record | B | B | B | B | B | B | B | B | B | B |
| degraded | new | B | B | B | B | B | B | B | B | B | B |
| degraded | devices | B | B | B | B | B | B | B | B | B | B |
| degraded | legacy | B | B | B | B | B | B | B | B | B | B |

## Z5 measurements

| Sample | JavaScript heap | DOM nodes | Requests |
| --- | ---: | ---: | --- |
| Start of replay | 6,344,332 bytes | 750 | 7 observed during startup |
| End | NOT RUN | NOT RUN | NOT RUN |

| Short replay metric | Result |
| --- | --- |
| New approvals | 16 observed, 4,800–6,307 ms, 10 over 5 s |
| Focus, draft and retained-row order | Preserved on all 16 sampled ticks |
| Scroll | Stayed at 0. A nonzero starting scroll was not exercised. |
| Event cursor | Sampled `since` values advanced, with no full event-gap assertion |
| Growth over 20%, hidden tabs and backoff | NOT RUN |

The first run also saw a refused connection at about one minute. The replay advanced through 16 ticks before being stopped for U-008. The first interruption was not reproduced as a daemon defect.

The published replay completed a separate 91-second sample with 17 updates.

| Published short replay | Start | End | Change |
| --- | ---: | ---: | ---: |
| JavaScript heap | 6,320,264 bytes | 7,877,672 bytes | +25% |
| DOM nodes | 750 | 1,145 | +53% |
| Requests observed in the previous 60 seconds | 7 during startup | 24 | Startup has no full comparison window |

U-009 records the two threshold misses. The 20-minute comparison remains unverified.

## Z9 measurements

| World | Usable inbox | Tap feedback | Scroll and long tasks | Throttled bundle transfer |
| --- | --- | --- | --- | --- |
| Crowded | NOT RUN | NOT RUN | NOT RUN | NOT RUN |
| Overnight | NOT RUN | NOT RUN | NOT RUN | NOT RUN |

## Device and browser limits

The completed work used installed Chrome and pinned Playwright Core on loopback. A physical phone, Safari, iOS, Firefox, WebKit, a screen reader, a second device on a real tailnet, mobile networks and the physical on-screen keyboard remain unverified. The W8-3 pairing-button remeasurement did not run before the P1 stop.

## Claims check

```bash
bash app/scripts/e2e-ui.sh decisions
bash app/scripts/e2e-ui.sh faults
bash app/scripts/e2e-ui.sh live 90
bash app/scripts/e2e-ui.sh sessions
```

The last command is a failing reproduction on the recorded base. It prints `403 foreign_origin` and the `null` origin classification. The [findings](UI_FINDINGS.md) give the expected outcomes and the checkout-local artifact paths. The working tree ownership check covers only `app/` changes.


On published commit `e7bf3e5`, the decision and fault probes exited successfully, the short live replay finished, and the pairing probe failed again with `403 foreign_origin` and `Origin: null`. Evidence is in `app/.work/order-5-published-*.log`. The branch was rebased locally and its previous published tip was retained in the ancestry, allowing a fast-forward push.
