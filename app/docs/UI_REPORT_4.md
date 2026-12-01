# UI order 4 report

The run started on `origin/main` at `4bb5bd8`. It stopped during Z2 at U-002. The real daemon’s `/legacy` response produces horizontal scrolling at 160 CSS px, and correcting the server-rendered layout requires a change under `crates/`. The remaining checks are marked **NOT RUN** under the work order’s stop condition.

## Findings by severity

| Severity | Count | Fixed | Open |
| --- | ---: | --- | --- |
| P0 | 0 observed | | |
| P1 | 1 | U-001 | |
| P2 | 3 | | U-002, U-003, U-004 |
| P3 | 0 observed | | |

See [findings and Rust reproduction commands](UI_FINDINGS.md). The measured record-heading overflow was fixed in the app. No Rust files were edited.

## Commit timestamps

| Commit | UTC | Work |
| --- | --- | --- |
| `7c1b5f4` | 2026-12-01T18:18:21Z | Saved the order and recorded the base |
| `e53d7a6` | 2026-12-01T18:23:52Z | Added real daemon fixtures |
| `8c21afb` | 2026-12-01T18:25:13Z | Recorded the failed width assertion and fixed the Exact record heading |
| `715613f` | 2026-12-01T18:27:40Z | Published the findings and recorded the Z2 stop |

## Z1 fixture coverage

All eight named fixture commands ran using the real daemon. Nonempty fixtures used the CLI, MCP shim and HTTP. Solo-day had 20 records, 6 approvals and 2 holds. Overnight had 60 records, 25 approvals, 3 holds and 3 items in `needs_check`. Crowded had 500 records, 200 approvals and 50 holds.

- **NOT RUN: approval aging.** The public fixture paths create fresh approvals. The five approvals older than a day were not seeded.
- **NOT RUN: a renderable invalid project.** The invalid eighth project refused daemon startup with `E-CFG-010`. The browser fixture offers eight valid projects, including an empty eighth project and names with case, hyphens, digits and Unicode.
- **NOT RUN: every optional field absent.** The degraded fixture uses ordinary records with omitted optional input. Fresh approval fields produced by the daemon were present.
- **NOT RUN: full hostile corpus across every field.** The hostile fixture uses inert text samples in titles, criteria, approval summaries and rejection notes. The complete Z7 corpus and remaining field coverage did not run.

## Z2 screen and size coverage

Chrome rendered 248 of 800 combinations before the stop. The harness recorded dimensions, short-side target sizes, a sample of the first seven Tab stops, landmarks, style-based contrast, page exceptions and HTTP statuses, with one screenshot per rendered combination. Coverage does not establish a complete accessibility audit. Independent 200% user-font enlargement, dark mode and reduced-motion behavior did not run. The 160 px and 180 px cases used narrow CSS viewports as zoom equivalents.

**R** means run. **N1** means NOT RUN because the empty fixture had no matching row. **N2** means NOT RUN because the Rust-owned layout finding stopped the run. Size columns are CSS pixels.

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
| overnight | sign-in | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | pair | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | inbox | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | approval | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | hold | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | board | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | record | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | new | R | R | R | R | R | R | R | R | N2 | N2 |
| overnight | devices | R | R | R | R | R | R | R | N2 | N2 | N2 |
| overnight | legacy | R | R | R | R | R | R | R | N2 | N2 | N2 |
| crowded | sign-in | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | pair | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | inbox | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | approval | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | hold | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | board | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | record | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | new | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | devices | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| crowded | legacy | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | sign-in | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | pair | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | inbox | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | approval | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | hold | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | board | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | record | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | new | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | devices | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| hostile | legacy | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | sign-in | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | pair | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | inbox | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | approval | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | hold | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | board | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | record | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | new | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | devices | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| multilingual | legacy | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | sign-in | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | pair | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | inbox | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | approval | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | hold | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | board | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | record | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | new | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | devices | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| many-projects | legacy | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | sign-in | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | pair | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | inbox | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | approval | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | hold | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | board | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | record | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | new | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | devices | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |
| degraded | legacy | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 | N2 |

## Remaining stages and measurements

| Stage | Result |
| --- | --- |
| Z3 decisions | NOT RUN: stopped in Z2 |
| Z4 fault injection | NOT RUN: stopped in Z2 |
| Z5 live traffic for 20 minutes | NOT RUN: stopped in Z2 |
| Z6 end-to-end sessions, deep links and restore | NOT RUN: stopped in Z2. Z2 used real pairing to set up its contexts. |
| Z7 hostile corpus assertions | NOT RUN: stopped in Z2 |
| Z8 form boundaries | NOT RUN: stopped in Z2 |
| Z9 throttled performance | NOT RUN: stopped in Z2 |

| Measurement | Start | End |
| --- | --- | --- |
| Z5 JavaScript heap, DOM nodes and requests per minute | NOT RUN | NOT RUN |
| Z5 refresh latency, focus, scroll, draft retention and cursor behavior | NOT RUN | NOT RUN |

| Z9 world | First content and usable inbox | Tap feedback, long tasks and scroll |
| --- | --- | --- |
| Crowded | NOT RUN | NOT RUN |
| Overnight | NOT RUN | NOT RUN |

A physical phone, Safari, iOS, Firefox, WebKit, a screen reader, a second device on a real tailnet, mobile networks and the physical on-screen keyboard remain unverified. The completed checks used the installed Chrome with pinned Playwright Core on loopback. Fish and non-loopback peer prerequisites were outside these completed stages.

## Claims check

From the repository root with the pinned setup and a built daemon, use these commands.

```bash
for world in empty solo-day overnight crowded hostile multilingual many-projects degraded; do
  bash app/scripts/e2e-ui.sh world "$world" || break
done
bash app/scripts/e2e-ui.sh world many-projects --invalid-project
bash app/scripts/e2e-ui.sh layout solo-day 160 record --assert-width
bash app/scripts/e2e-ui.sh layout solo-day 180 record --assert-width
bash app/scripts/e2e-ui.sh layout solo-day 320 pair
bash app/scripts/e2e-ui.sh layout solo-day 320 legacy
bash app/scripts/e2e-ui.sh layout solo-day 160 legacy --assert-width
```

The last command is a failing reproduction. Its assertion reports the 172 px scroll width. The original matrix evidence remains under `app/.work/z2/` and in the per-world JSON logs. No temporary world directory or spawned daemon remained after the stop.

The listed claims were replayed on published commit `715613f`. All eight fixture probes and the invalid-project rejection ran. The Exact record regression passed at both widths. The Pair and legacy target measurements reproduced, and the 160 px legacy assertion failed again at 172 px. The fast gate printed `UI VERIFY OK 52 tests`. The replay ran no new matrix combinations or later Z stages. Logs are under `app/.work/z2-published-*`.
