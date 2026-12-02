# UI progress

- Started 2026-12-01T08:53:04Z
- Target end 2026-12-01T18:53:04Z
- Baseline 3919e9563ae5be8e0f16d493f1bb2091c30b89c9
- DN-U1. Use a separate Board checkout so the Rust agent can continue working on main.

## U0

- Probe the pinned Exact checkout before choosing the app structure.
- Touch the scaffold, app scripts, pin, and spike notes if the build path is viable.
- Check static output, deep paths, CSP, and same-origin requests.
- Verify setup and build repeatability and run the initial UI gate.
- The main risk is the web runtime requiring a CSP capability the daemon disallows.

- DN-U2. Keep the candidate SHA in the spike report until a hello build
  earns a pin.
- DN-U3. Use the already-installed Bun 1.4.2 binary for the selected
  checkout's probes.

| UTC | ID | Branch | Tests | Result |
| --- | --- | --- | --- | --- |
| 2026-12-01T08:55Z | U0 | wip/ui-U0 | 0 | Setup stops at the Rolldown import. See [UI_BLOCKED_U0.md](UI_BLOCKED_U0.md). |
| 2026-12-01T08:55Z | U1–U8 | — | 0 | Skipped under T1. |

## Amendment 1

- Restarted U0 at 2026-12-01T09:02:51Z. Its fresh 100-minute box ends at 10:42:51Z.
- The original run reached the work order's registry restriction. Amendment 1 permits the pinned Exact package and Rust tooling downloads.
- Commit e34da9b adds [G1–G5](UI_API_REQUESTS.md) before resuming the spike.
- Move the UI documents under app/docs and verify the frozen dependency install.
- Prioritize Q2. Check both the app root and a deep link under the existing CSP.
- Run the remaining U0 checks after the mount probe. The main risk is that stock generated assets resolve through an HTML base element.

- DN-U4. Keep Exact's compiled /app/ mount and package root-relative
  shell assets without a base element or optional inline scheme script.
- DN-U5. Provision the pinned packages and Rust toolchains for the
  JavaScript web build. Reuse the installed Chrome.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:14:34Z | U0 | 8 | Go. Both CSP paths passed, including a real-daemon session. |

## U1

- Add the typed API module, defensive text and time formatting, and the
  session shell to app/ui.
- Extend the fixture daemon and verify every documented route and the
  sign-in outcomes.
- The main risk is browser-specific API behavior entering reusable code.
  Keep request transport injectable and call it through Exact's data seam.
- DN-U6. Use system sans and mono stacks while the product fonts remain
  a U7 decision.
- DN-U7. Keep workflow urgency in the inbox itself. Give Needs you the
  strongest hierarchy, use ink and white for the shell, teal for active
  status and amber for holds. Keep dense data and fingerprints secondary.
- DN-U8. Place route destinations in a left rail on wide screens and a
  bottom bar on narrow screens. Needs you will put list and detail on one
  line at wide widths and give each its own screen at narrow widths.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:22:11Z | U1 | 32 | Contract shell, API fixtures and six sign-in form scenarios passed. |

## U2

- Add inbox projection, route-driven selection and responsive list/detail
  composition. Keep daemon order and G1–G3 fallbacks.
- Connect the poll clock to Exact's visibility signal and refresh the
  list when the cursor advances.
- Check browser tab counts, keyboard selection and deep links at narrow
  and wide widths.
- The main risk is an earlier project's response applying after a
  switch. Scope poll results and inbox reads to the active project.
- DN-U9. Give the inbox most of the signed-in screen. The quiet navigation
  rail and smaller detail metadata leave the pending item titles dominant.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:25:54Z | U2 | 36 | Inbox layout, keyboard selection, deep links, retry and live indicator verified in Chrome. |

## U3

- Add approval and hold action state, conflict messages, focus targets,
  and verdict display when the daemon exposes a record ID.
- Exercise decision payloads and simulate the two conflicts through the
  browser fixture.
- The main risk is a repeated write or an action against a replaced
  summary. Bind decisions to the displayed hash and disable the controls
  during the request.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:32:01Z | U3 | 39 | Approval conflicts, keyboard cancellation, status focus and second-tap hold withdrawal checked in Chrome. |

- DN-U10. Run the existing Rust gate with the ignored UI bundle
  temporarily set aside. The S1 placeholder test asserts the placeholder
  file and source. Restore the bundle after the gate.

## U4

- Add Board grouping, bounded rendering, record fields and step/verdict
  detail. The main risk is treating malformed legacy JSON as display data.
- Verify lifecycle order, unknown status, the 200-row cap and missing
  records through projection and browser tests.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:34:22Z | U4 | 42 | Lifecycle ordering, record deep links and the first 200 of 500 records checked. |

## U5

- Add the New item form and a request key scoped to each form instance.
- Verify required fields, duplicate activation, and text retained after
  a 409. The main risk is losing input between a failed request and retry.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:36:17Z | U5 | 44 | New item retains values after conflict and uses a fresh key after reopening. |

## U6

- Feature-detect the Devices destination and build the list, revoke and
  short-lived pairing UI. The main risk is keeping a pairing code after
  leaving its screen.
- Exercise unsupported devices, explicit confirmation, expiry fallback
  and clearing the code on navigation against the mock.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:38:51Z | U6 | 46 | Device visibility, revoke confirmation and ephemeral pairing checked against mock. |

## U7

- Check keyboard order and narrow widths across all five screens. Fix
  any horizontal overflow and put a cap on each bundle measurement.
- Keep the system font decision small. Test files from the vendor
  repository where their licensing and size are clear.
- The main risk is a visual regression from hidden focus or from text
  wrapping in unusually narrow viewports.

- DN-U11. Use IBM Plex Latin1 regular and semibold from IBM's repository.
  Exact's Contract compiler rejects WOFF2 sources at the pin, so the web
  app loads them through a local stylesheet and keeps system monospace.
- DN-U12. Set the initial release budgets to twice the measured 638,779
  raw bytes and 190,634 gzip bytes. Keep the font license in the bundle.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:43:41Z | U7 | 47 | Tab order, 320px layout and locally hosted fonts verified in Chrome. |

## U8

- Seed and exercise a real daemon through the existing CLI and MCP shim.
- Compare direct daemon and proxy headers, and assert state changes
  through owner reads after browser actions.
- Run the release and Rust gates and document the final contract.
- The main risk is a test exercising the mock behavior by accident.
  Use an OS-assigned daemon port and assert the seeded database state.

| UTC | ID | Tests | Result |
| --- | --- | --- | --- |
| 2026-12-01T09:50:16Z | U8 | 49 | Five real Chrome runs passed, including three direct-daemon and two proxy runs. |

- DN-U13. Seed an isolated review workflow through the CLI and MCP shim.
  Specify the normal coding workflow in the New item scenario because
  the fixture adds a second workflow that applies to tasks.

## UI order 2

- Start UTC 2026-12-01T14:01:00Z
- Base 7986124
- V1 adds real pairing, revocation and non-loopback login checks. The main risk is matching S5 device session and response shapes.

V1 passed the UI gate and both real-daemon checks, including Chrome pairing and revocation and the wildcard-daemon tailnet check. The real inbox required a compatibility read for record titles carried in `fields_json`.

V2 covers five owner errors in Chrome, including the numeric Retry-After header, and uses the same copy on decisions and session checks.

V3 seeded both an MCP approval with a creation event and legacy workflow gates without one. Chrome checked expanded record titles, step names and ages, then removed the fields from an actual response and checked the fallbacks. UI gate passed 51 tests.

V4 rebased onto main at 2723f9d, which includes G3–G5. Both real-daemon modes checked the hold and step expansions, absent-field behavior and cursor reads. The UI gate checked Show more against paged and legacy Board replies.

V5 documents the phone check with fish commands. The CLI uses the loopback daemon to mint and revoke, while the phone uses the tailnet bind. Fish syntax and the CLI flags were checked locally.

V6 ran the claims check with app/dist built. The UI gate passed 51 tests, both real-daemon Chrome checks passed, and the Rust gate passed 623 tests. The final evidence and commit timestamps are in [UI_REPORT_2.md](UI_REPORT_2.md).

## UI order 3

V7-1 used main at 3db0967. The old real-daemon assertion failed because new workflow gates now carry created_at. Both seed modes and the 51-test UI gate passed with slim projections and approval-row timestamps. The UI now takes nested titles only from title.

V7-2 makes the non-loopback peer and fish checks optional when their prerequisites are missing. The normal runner passed with both available. An isolated replay with fish removed from PATH and no tailnet interface supplied to the probe finished successfully and reported all three skips.

V7-3 readiness checked at 2026-12-01T15:25:07Z after rebasing onto 9b793cc. W4-1 was absent from main, so V7-3 is waiting. The rebased V7-1 and V7-2 tree passed the claims check with 52 UI tests and 624 Rust tests. See [UI_REPORT_3.md](UI_REPORT_3.md).

V7-3 resumed on 250a007 after W4-1 and W4-2 landed. The single-daemon guide covers loopback pairing, schema 7 and the pre-migration backup check. Both real-daemon modes passed mandatory wildcard pairing with and without a tailnet address supplied to the optional probe. The bare-address checklist addendum is waiting for W5-5.

## UI order 4

Started 2026-12-01T18:18:21Z on `origin/main` at `4bb5bd8584867f1edff1236bc07a20a34b4b57e5`. The [order](UI_ORDER_4.md) is saved verbatim.

Z1 verified eight real worlds through CLI, MCP and HTTP. The daemon refused to start with an invalid eighth project. The renderable eight-project world uses a valid empty eighth project. Fresh approvals are dated by the daemon clock, so the five day-old rows and a fully omitted optional-field response remain unverified.

Z2 stopped on U-002. The Rust-rendered /legacy board measured 172 px wide in a 160 px viewport in two real worlds. U-001 was fixed with a failing-then-passing Chrome width assertion. The partial coverage, findings and stop are recorded in [UI_REPORT_4.md](UI_REPORT_4.md).

## Reprise Z3–Z9

Rebase sur `da9d324517a1a716ece42fa887e2d27d007dc6ca`. La reprise suit [les consignes reçues](UI_ORDER_5.md).

Order 5 stopped on U-008, a reproducible P1 in the daemon’s native Pair form. Z3, Z4 and Z5 yielded partial evidence. The exact continuation and coverage are recorded in [UI_REPORT_5.md](UI_REPORT_5.md).

## UI order 6

Wait started 2026-12-02T09:33:02Z. The first fetch saw `origin/main` at `0277c16` without W9-1. See [the order](UI_ORDER_6.md).
W9-1 landed on `origin/main` (`27a9f09`, seen at 2026-12-02T09:53:09Z on `61be492`). `ui/Z` was already rebased on it; the daemon and UI bundle were rebuilt and `ui-verify.sh` passed 52 tests. The native Pair click, `/login` and both `/legacy` decision buttons now return 303 same-origin, and all seed helpers pair through the native click. The remaining Z1–Z9 work ran to completion; findings, coverage and measurements are in [UI_REPORT_6.md](UI_REPORT_6.md). U-006 fixed as FIX-006. New findings U-010 (aged approvals not first) and U-011 (spent code in history).

## UI order 7

Started on `ui/Z` at `0bcc01c` (not merged). See [the order](UI_ORDER_7.md) and [the report](UI_REPORT_7.md). Foreground poll is 3 s plus at most 300 ms of jitter. Forty arrivals: median 3,303 ms, none over 5 s, quiet events about 17/min. `warm.js` cut crowded usable time from 4,362 ms to 3,704 ms. Overnight usable stays about 3.09 s, roughly 90 ms over the 3 s budget, limited by the entry chunk. Detached CDP nodes rise by 21 on the first settled list edit and then stay flat. `ui-verify.sh` prints UI VERIFY OK 54 tests. U-002, U-003 and U-004 were remeasured closed on the W9-2 daemon, which is on `origin/main` and not in this branch.

## UI order 10

Finished 2026-12-02 on `ui/settings-agents`, rebased onto `origin/main` at `15741b2`. Navigation is Needs you, Board, Agents, Settings. `/devices` redirects to Settings Devices and keeps `?project=`. The Board has a New item link that returns to the Board and highlights the new row when the daemon sends `record_id`. Settings adds Account, Devices, Projects, Network, Timing, and About. Agents is read only. Timing stays the unavailable sentence. Appearance, storage, notifications, and loop state were not built. Three requests were appended to [UI_API_REQUESTS.md](UI_API_REQUESTS.md). `ui-verify.sh` prints UI VERIFY OK 66 tests. `scripts/verify.sh` prints VERIFY OK 751 tests. Details are in [UI_REPORT_10.md](UI_REPORT_10.md).

## UI order 11

Roadmap, Releases, Product and the approved-token Theme preview are covered by
the packaged-browser gate and the temporary-daemon planning check. The PM
approval diff, pending token comparison, and initial release workflow gaps are
recorded in [UI_API_REQUESTS.md](UI_API_REQUESTS.md). See
[UI_REPORT_11.md](UI_REPORT_11.md) for the click coverage and fixture details.
