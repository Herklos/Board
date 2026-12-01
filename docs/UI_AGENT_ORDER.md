# HBoard: UI agent prompt, the Exact app

2026-12-01

This order sends a second build agent, the UI agent, to build HBoard's web and phone app with Exact while the Rust agent keeps working on the daemon in parallel. It is self-contained: the UI agent needs this document, the repository, and the design files the owner puts in `app/design/`.

## 1 Mission and boundaries

The deliverable is an Exact app in `app/ui/`, compiled to static files in `app/dist/`, that the daemon serves under `/app/` on its own port and origin. It has five screens: sign-in, Needs you (list, detail and decisions), Board, New item, and Devices. It is one responsive bundle: at 1024 px and wider it is a master-detail layout with a sidebar; at 360 to 600 px it is a single column with a bottom bar. "Phone" here means that same bundle in a phone browser. Native iOS and Android builds are out of scope and locked; the code must simply not make them harder.

Starting state: `origin/main` at `8c9cc64` or later. The Rust agent is working through its own order (F3, then S1 to S5) and pushes to the same `main` while you work. Pull with rebase before every push.

### Who owns what

| Path | Owner | Rule |
| --- | --- | --- |
| `app/ui/**`, `app/scripts/**`, `app/exact.pin` | UI agent | yours |
| `app/docs/UI.md`, `app/docs/UI_SPIKE.md`, `app/docs/UI_API_REQUESTS.md`, `app/docs/UI_PROGRESS.md`, `app/docs/UI_REPORT.md` | UI agent | yours |
| `app/design/**` | owner | reference files; read, never edit |
| `crates/**`, `Cargo.toml`, `Cargo.lock`, `scripts/verify.*` | Rust agent | never edit, not even a typo |
| `app/README.md`, `app/placeholder/`, `crates/hboard/build.rs` | Rust agent (step S1) | read only. Once `app/README.md` exists you may append one section titled `## Building the UI`; change nothing else in it |
| `.gitignore` | shared | append lines only |
| Other files in `docs/` and `README.md` | Rust agent | read only |

Why `app/docs/` and not `docs/`: the Rust gate's test `b1_readme` scans every `docs/*.md` and checks that each backticked `.md`/`.sh`/`.fish`/`.yaml` path exists and each fenced `hboard` command parses. This order, written before its files exist, would turn the Rust gate red. Files under `app/docs/` are not scanned. Never create a file in `docs/`.

If the UI needs something from the daemon that it does not do, you do not write Rust. You write the request in `app/docs/UI_API_REQUESTS.md` (section 3 lists the first ones) and build against a fixture of the requested shape, with a fallback when the field is absent.

### Authorisation

| Item | Status | Note |
| --- | --- | --- |
| U0 to U8 (section 5) | go | this is the written "go" for these items only |
| Web manifest, service worker, installable app (S7) | locked | do not start |
| Notifications (S8), service install (S9), native shells (S10) | locked | do not start |
| iOS, macOS, Android and other native targets of Exact | locked | the web target only |
| Any change under `crates/` | not authorised | write an API request instead |
| Licence, releases, publishing, GitHub settings or CI | not authorised | owner decisions |

## 2 How to work

Nobody will answer questions during the run. When this order is silent, take the smaller and more reversible option, record it as a numbered decision in `app/docs/UI_PROGRESS.md` (DN-U1, DN-U2, ...), and carry on. The progress file is the memory of the run: write its start time (`date -u +%FT%TZ`), the target end (start plus 10 hours) and the baseline, then reread it after every item.

### Tools and network

- Exact is a framework you build from a repository checkout. It is pre-1.0, changes daily, has no packaged release and no API stability promise (its README, read on 2026-12-01). So the app builds against **one pinned commit**, written in `app/exact.pin` (one 40-hex line). `app/scripts/setup.sh` and `setup.fish` clone `expo/exact` into `app/.exact/` (git-ignored) at that commit, then run `bun scripts/exact.mjs setup`. Choose the pin in U0, after the hello app builds; record the date. Never move it silently: a bump happens on branch `ui/exact-bump` with a line in the report.
- Exact needs Rust (already installed here) and Bun at the version its `package.json` pins (the README says 1.4.2). Check `bun --version` first. If Bun is missing, install it from the `bun` npm package or from the release asset on `github.com/oven-sh/bun/releases`; never pipe a script from any other host into a shell. Node and npm are not needed by Exact.
- Network: crates.io, GitHub, and the npm registry for the Bun install only. No other site, no real LLM, no paid API. The built app itself makes no request outside its own origin.
- Disk: Exact's checkout and build output are large. Require 15 GB free at start (`df -h .`); below 5 GB after cleaning is stop condition T4.

### The same-origin dev loop

Exact's dev server (`bun exact.mjs web`, port 8765) is a second origin. The daemon's UI cookie is `SameSite=Strict`, the daemon has no CORS code, and its POSTs are refused unless `Origin` or `Host` equals the daemon's own bound address. A page on another origin therefore cannot sign in or decide anything. Do not add CORS; do not run the app on 8765 against a daemon.

Instead, write three small Bun scripts with no dependencies, in `app/scripts/`:

- `dev-proxy.ts`: serves `app/dist` under `/app/` with the exact headers section 3 specifies, and forwards every other path to the daemon (`--daemon <url>`, default the address in `~/.hboard/daemon.addr` if it exists, else `http://127.0.0.1:7878`). On forwarded requests it rewrites `Origin` and `Host` to the daemon's own address, passes cookies in both directions, and rewrites `Location` headers back to the proxy. The browser sees one origin.
- `mock-daemon.ts`: serves fixtures for every route in section 3, including the error paths (401, 403, 409 `summary_changed`, 409 `already_decided`, 429, 5xx, slow responses). Tests run against it. Keep it in step with the contract table; a test fails if a route in the table has no fixture.
- `seed-demo.sh`: starts a real daemon in a temporary `HOME` on port 0 and fills it with real data (pending approvals, a hold, a few records) through the existing CLI and the MCP shim, reusing what `scripts/demo.sh` does without editing it. Real-daemon checks use this.

Once the Rust agent's step S1 is on `main`, the daemon can serve the bundle itself: `HBOARD_APP_DIR=app/dist hboard daemon`. Then the proxy is optional, and U8 checks that path.

### The loop for every item

1. Read the item's spec in section 6. Write five lines in the progress file: files to touch, tests to add, the main risk.
2. Write the tests first, one per acceptance line, and confirm they fail for the right reason.
3. Implement the smallest change that passes.
4. Run `bash app/scripts/ui-verify.sh`, the UI gate. It stops at the first failure and ends with one line, `UI VERIFY OK <n> tests`, only if all passed: build the web target into `app/dist`; `exact test web`; the Bun tests of the scripts; the bundle budget; the no-external-URL scan; the contrast check on the design tokens; and, if U0 found a headless browser, a load of the built app under the required CSP that fails on any violation. U0 writes this gate; until then the gate is the commands U0 has proven.
5. One commit per item, message `UI-<ID>: <summary>`, body listing the tests added and the new total. Work on `ui/<ID>` and fast-forward into `main` after `UI VERIFY OK`. Push with `git pull --rebase` first; if the rebase brings in Rust changes, run `bash scripts/verify.sh` once on the result before pushing, and if that is red because of Rust code you did not touch, push nothing and say so. Never force-push.
6. Tag `checkpoint/ui-<ID>` and push the tag. Append one row to the progress file: UTC time, ID, commit, minutes, test total, one line on anything surprising.

### Blocked protocol

An item is blocked when it passes twice its timebox, or the same failure survives three different fixes. Commit what exists to `wip/ui-<ID>` and push; write `app/app/docs/UI_BLOCKED_<ID>.md` with what was tried, the last 40 lines of the failing output, your best hypothesis and the decision the owner must take; mark the row blocked; move to the next row that does not depend on it.

### Resource hygiene

- Every script and test uses a temporary `HOME` and port 0 for daemons. Nothing touches the real `~/.hboard` or port 7878.
- Every spawned process (daemon, proxy, mock, dev server) is killed by `trap` in scripts and a drop guard in tests. After each gate run, `pgrep -f 'hboard|exact|dev-proxy|mock-daemon'` must show nothing of yours.
- Long commands run under `timeout`: 1800 s for an Exact build, 900 s for tests, 120 s for probes, 30 s for the rest. One build at a time.
- A heartbeat line (UTC time, current item) goes to `app/.work/heartbeat.log` every 30 minutes; the file is git-ignored.

## 3 The daemon contract

The app talks to the daemon only through the routes below, read from the code at `a657ecd`; the status and read-route behaviour was also probed on a throwaway daemon. The mock daemon mirrors this table, and the table is the first thing to update when the daemon changes. A project is chosen with `?project=<name>`; the names come from `/v1/status`.

| Route | Credential today | Request | Answer |
| --- | --- | --- | --- |
| `GET /v1/status` | owner cookie; none gives 401 `no_ui_cookie`; a role token gives `wrong_credential` | none | `{ok, version, started_at, uptime_secs, last_sweep_at, now, projects:[{name, records:{<status>:n}, open_approvals, holds, leases:[{step_id, holder, expires_at, age_secs}], db_bytes, schema_version}]}`. Use it as the session probe. |
| `POST /login` | none; the secret is the credential | JSON `{secret}` or form `secret=` | 200 `{ok:true}` with `Set-Cookie: hboard_ui=...; HttpOnly; SameSite=Strict; Path=/`; 401 `bad_secret`; 403 `foreign_origin` |
| `POST /logout` | Origin check | none | 200 `{ok:true}`, cookie cleared |
| `GET /v1/needs-you` | **none today** (see the note below) | none | `{approvals:[Approval], needs_check:[Step], holds:[Hold], waiting_spec_rows:[Record]}` |
| `GET /v1/board` | **none today** | none | `{records:[Record]}`, all of them |
| `GET /v1/records/{id}` | **none today** | none | `{record, verdicts:[Verdict]}`; 404 `{error:"not found"}` |
| `GET /v1/events` | **none today** | `since=<seq>` | `{events:[Event]}`, ascending by `seq` |
| `POST /v1/approvals/{id}/decide` | owner cookie, Origin check | JSON `{decision:"approve"\|"decline", summary_hash, note?}` | 200 `{ok, approval_id, state, step_state}`; 400 `bad_decision`; 404 `no_approval`; 409 `already_decided`, 409 `summary_changed`, or an engine error |
| `POST /v1/holds/{target}/release`, `/reopen`, `/withdraw` | owner cookie, Origin check | withdraw takes `{reason}`; `{target}` is percent-encoded (`default#r12` is `default%23r12`) | 200 `{ok, action, target, result}`; 409 engine error |
| `POST /v1/records` | owner cookie, Origin check | JSON `{title, criterion, kind?, workflow?, cited?, source?}`; `cited` is one comma-separated string; optional `Idempotency-Key` header | 200 `{ok, result}`; 400 `bad_fields`; 409 engine error |

Every error from a POST has the shape `{ok:false, error:{code, rule, next}}`. `rule` and `next` are written for people: show them, as plain text.

**The four unauthenticated reads.** `needs-you`, `board`, `records/{id}` and `events` answer 200 without any credential today. The Rust agent has been told to put the owner credential and a peer check on them in its step S4. Until that lands, a signed-out browser can still read them, so the app must not infer "signed in" from a successful read. It decides with `GET /v1/status`: 200 means signed in, 401 means show the sign-in screen. After S4 the reads return 401 too, and the app handles that the same way. Always send credentials with every request (`credentials: same-origin`) so both phases work.

### Shapes

| Type | Fields |
| --- | --- |
| Approval | `id`, `step_id`, `summary`, `summary_hash`, `state`, `decided_by`, `decided_at`, `note` |
| Step | `id`, `run_id`, `record_id`, `flow_index`, `name`, `role`, `team`, `state`, `attempt`, `max_attempts`, `lease_owner`, `lease_expires_at`, `last_activity_at`, `next_run_at`, `commit_sha`, `payload_json` |
| Hold | `target` (`<project>#<id>` or `team:<name>`), `reason`, `who`, `since` |
| Record | `id`, `project`, `kind`, `status`, `fields_json`, `links_json`, `team`, `workflow`, `run_id`, `frozen_digest`, `hold_json`, `version`, `created_at`, `updated_at`. The three `_json` fields are JSON **strings**: parse them, and treat a parse failure as an empty object, never a crash. |
| Verdict | `id`, `step_id`, `record_id`, `decision`, `reason_code`, `failing_clause`, `note`, `commit_sha`, `digest`, `verifier_session`, `created_at` |
| Event | `seq`, `at`, `project`, `record_id`, `step_id`, `session_id`, `kind`, `idempotency_key`, `result_json` |

The decision rule is the one the design shows and the daemon enforces: send the `summary_hash` of the approval as it was displayed. If it changed, the daemon answers 409 `summary_changed`; the app then reloads the approval, shows what changed, and asks again. It never retries the decision on its own.

### What the API does not give the design yet

The design shows a title, a flow name and an age on every approval. The API gives an approval only its `step_id` and `summary` (the legacy page shows nothing more). These are additive requests to the Rust agent. Write them in `app/docs/UI_API_REQUESTS.md` with exact JSON examples and acceptance lines, and build the app so that each works with the field absent:

| # | Request | Fallback while absent |
| --- | --- | --- |
| G1 | Each `needs-you` approval gains `record: {id, title, kind, workflow, status}` and `step: {id, name, role, flow_index, state}` | Show the first line of `summary` as the title and the `step_id` as the flow |
| G2 | Each approval gains `created_at` | Omit the age |
| G3 | Each `needs-you` hold whose target is a record gains `record: {id, title, kind, workflow, status}` | Join the hold's target to `/v1/board` records by id |
| G4 | `GET /v1/records/{id}` gains `steps:[Step]` | Show verdicts only |
| G5 | Board and events accept `limit` and `after` | Render the first 200 records and a "show more" control; poll events with `since` only |

The design also shows "checked by a different model family" and test evidence. Show those only if the data is in `summary` or a verdict note. Never invent a claim the daemon did not make.

### Planned daemon changes (the Rust agent's step S1 to S5)

These are not on `main` yet. Detect them by the answer, never by version, and degrade quietly:

- `/app/` serving with its own headers (S1). Until then the dev proxy stands in. The headers are the contract for the app: `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'`, plus `nosniff` and `Referrer-Policy: no-referrer`. The dev proxy sends exactly this. So: no inline script, no `eval`, no external font, image or request, no WebAssembly unless U0 shows it is needed (then it is the owner's decision, stop condition T10).
- `/app/<path without an extension>` serves `index.html`, so path routing works; `/app/<path with an extension>` that is missing is 404.
- Owner routes `GET /v1/owner/devices`, `POST /v1/owner/devices/{id}/revoke`, `POST /v1/owner/pair-codes` (S5). A 404 means hide the matching controls.
- `403 source_not_allowed` (the peer is not on loopback or the tailnet), `403 pair_required` (the secret was typed on a non-loopback device), and `429` with `Retry-After` from `/login` (S4, S5). Each has its own message in the app. `/pair` is a server-rendered page, not part of the app.

## 4 The design to build

Three screens are designed and interactive: web Needs you (master-detail), phone Needs you, and phone approval detail. The owner places the sources in `app/design/` (`Main.dc.html`, `NeedsYou.dc.html`, `Approval.dc.html`, `canvas.json`). They are HTML for a design tool: read them for layout, copy and states, but do not port their markup. If the folder is missing, this section is the design. The other screens (sign-in, Board, New item, Devices) are specified here in words, to the same look.

### Look

| Token | Value | Use |
| --- | --- | --- |
| ground | `#F5F6F4` | page background, inset cards |
| surface | `#FFFFFF` | sidebar, detail pane |
| border | `#DDE1DD` | all hairlines |
| ink | `#15191C` | titles, primary button fill |
| ink-2, ink-3, muted | `#2B3238`, `#4A535D`, `#5B6470` | body, secondary, captions |
| accent, accent-ink, accent-wash | `#0B6B63`, `#084C47`, `#E3F1EF` | approval kind label, selected nav, live dot |
| amber | text `#8A4B08` on `#FBF0DC`, strong text `#5A3305` | holds and warnings |
| red | text `#A32117` on `#FCE8E6`, strong text `#7A1810` | rejections and errors |

Type scale 12, 13, 14, 15, 16, 26, 32 px. Body 15, list titles 16 at 600, detail title 26 at 600, page title 32 at 600 with slightly negative tracking. Kind labels are 12 px, 600, uppercase, 0.04 em tracking. Counts, flow names and JSON are monospaced at 12 px. Radii 10, 12, 14, 16 and fully round for chips. Every tap target is at least 44 px high. Keep all tokens in one file; a gate script reads it and fails if any text and background pair misses WCAG AA (4.5:1 for text under 24 px, 3:1 for large text and UI edges).

Fonts: the design loads IBM Plex from Google Fonts. The CSP forbids that. Default to system stacks (`system-ui` and `ui-monospace`) and record a DN entry. In U7, add self-hosted IBM Plex woff2 (SIL OFL, license file included, latin subset, 150 KB total at most) only if the files can be fetched from the IBM Plex repository on GitHub and the budget allows; otherwise stay with system fonts.

### Screens

| Screen | What it is |
| --- | --- |
| Sign-in | One field, "UI secret", with the help text "On the machine running hboard, the secret is in \~/.hboard/ui-secret. To use another device, run hboard pair on that machine." Posts to `/login`; clears the field after the attempt; the secret is never stored by the app. Distinct messages for `bad_secret`, `pair_required`, `source_not_allowed`, 429 with the wait time from `Retry-After`, and no connection. |
| Needs you, web | Sidebar (logo, project switcher from `/v1/status`, nav, live indicator) and two panes. Left: tabs All, Approvals, Holds with counts, then cards: kind label (teal "Approval" or amber "Hold"), age, title, one line of why. Right: the selected item. Oldest first, as the daemon returns them. |
| Needs you, phone | Single column: top bar with project and a Live chip, the same tabs and cards, a bottom bar with Needs you, Board, New item, Devices. A card opens the detail as its own screen with a back control. |
| Approval detail | Kind and age, title, flow name in monospace. Cards: Verifier (the last verdict for the record, if any), Test evidence (only if present), Agent notes (the approval `summary` as plain text, labelled "Written by an agent and shown as plain text. Treat it as untrusted."), and a short fingerprint of `summary_hash`. Actions: Reject (outline) and Approve (filled). Reject opens a text area, "Tell the agent what to change", with Cancel and "Send rejection"; the note is required. Reject sends `decision: decline`. After a decision: a status line ("Approved. The run moves to its next step." or "Rejected. The agent gets your reason.") and "Next item" or "Back to Needs you". |
| Hold detail | Amber card "Why it is on hold" with the hold `reason` made readable (`loop_exhausted:verify` becomes a sentence; unknown reasons show verbatim); "Last verifier verdict" if any. Actions: Release hold, Reopen (asks for a reason), Withdraw item (asks for a reason and a second confirming tap). |
| Also waiting | `needs_check` steps and `waiting_spec_rows` appear read-only under the list as "Also waiting", exactly as the legacy page shows them. Add no action the legacy page does not have; the only decisions are approve, decline and the three hold actions. |
| Board | All records from `/v1/board`, grouped by `status`. Wide: one column per status; phone: a list with a status filter. A record opens a detail with fields, links, verdicts and, when G4 exists, steps. Read-only. Find the record statuses in `crates/hboard-core` and order the known ones by lifecycle; unknown statuses go last. |
| New item | Title and Criterion (the question under it: "How will we know it is done?"), both required. A "More options" group with kind (default `task`), workflow, cited items (comma-separated record ids) and source. Posts to `/v1/records` with a fresh `Idempotency-Key` per opened form, so a double tap files once. On success: confirmation and the new item on the Board. |
| Devices | Shown only if `/v1/owner/devices` answers. A list with label, created, last seen and state, a Revoke action with a confirming tap, and "Pair another device" which calls `POST /v1/owner/pair-codes`, shows the link with a Copy control and a five-minute countdown, and always shows the fallback line "or run hboard pair on the host". No QR code in the app. |

The design's navigation lists Needs you, Board, Records, Holds and Devices. Build Needs you, Board and Devices as top-level destinations, make "Records" the list view of the Board and "Holds" the Holds tab of Needs you, and record that in a DN entry.

### States every screen has

Loading (a skeleton, never a spinner on a blank page); empty ("Nothing needs you right now."); error (the daemon's `rule` and `next`, a Retry control); slow (a progress hint after 3 s); stale (a banner when the last successful refresh is older than 30 s); signed out (sign-in, with the page the person was on remembered in the URL, never the secret).

**Live.** There is no push channel. While the tab is visible, poll `GET /v1/events?since=<last seq>` every 5 s; when new events arrive, refetch Needs you; back off to 60 s on errors; pause when hidden; refetch when the tab becomes visible. The Live indicator is green when the last poll succeeded less than 15 s ago, amber "Reconnecting" after that, and never hides a failure.

### Rules for what the app shows

- **Agent-written text is untrusted.** Titles, summaries, notes, hold reasons and verdict notes are rendered as plain text nodes: no markdown, no HTML, no automatic links. Remove or visibly escape Unicode bidirectional controls (U+202A to U+202E, U+2066 to U+2069) and zero-width characters, so a text cannot reverse or hide what it says. Long strings wrap; nothing overflows the card.
- **Never claim what the daemon did not.** Show a verdict, evidence or a model family only if it is in the data.
- **A decision binds to what was shown.** Approve and Reject send the `summary_hash` of the text on screen. On 409 `summary_changed`, reload, show the new text with a banner "This changed while you were reading it", and stop. On 409 `already_decided`, say so and move on to the next item.
- **No double action.** A button is disabled while its request is in flight, and a decision is never retried automatically.
- **No secrets in the page.** Nothing goes to `localStorage`, `sessionStorage`, cookies written by script, the console or the URL. The app never reads the UI cookie.
- **Accessibility, WCAG 2.1 AA.** Visible focus ring; full keyboard operation (Tab order follows reading order, Enter and Space act, Escape cancels a reject or a confirm); `aria-pressed` on tabs; each result announced in a polite live region; icon-only controls have labels; the kind is always text, never only a colour; layouts work at 200 % zoom and at 320 px wide without horizontal scroll; respect `prefers-reduced-motion`; support dark mode only if Exact makes it cheap, else record that it is absent.

## 5 The queue, in dependency order

Nine items. Timeboxes are ceilings in minutes, not targets; they add up to 625 (10 h 25 min), so the run ends at hour 10 wherever it stands, and a typical item takes a third of its ceiling. U0 ends with a go or no-go: on a no-go the run stops there with the report (stop condition T1).

| # | ID | What it delivers | Needs | Box (min) |
| --- | --- | --- | --- | --- |
| 1 | U0 | Spike: Exact built at a pinned commit, the open questions answered, the UI gate and the three scripts started, a go or no-go | none | 100 |
| 2 | U1 | App shell: tokens, routing, typed API client, session probe and sign-in, polling engine, API requests written | U0 | 80 |
| 3 | U2 | Needs you list and tabs, web and phone layouts, live updates | U1 | 80 |
| 4 | U3 | Approval and hold detail, every decision, every conflict | U2 | 100 |
| 5 | U4 | Board and record detail | U1 | 70 |
| 6 | U5 | New item | U1 | 45 |
| 7 | U6 | Devices and pairing, feature-detected | U1 | 45 |
| 8 | U7 | Accessibility pass, fonts, budgets, polish | U2 to U6 | 60 |
| 9 | U8 | Integration against a real daemon, `app/docs/UI.md`, the report | all | 45 |

U4, U5 and U6 do not depend on U2 or U3, so if U3 is blocked they still go ahead. If U7 or U8 runs short, drop polish, never the report.

If the queue is exhausted before hour 10, run the whole gate five times in a row, then run every real-daemon scenario of U8 five times, and fix what fails. Stop early when two consecutive rounds find nothing.

## 6 Specs

One test per acceptance line, written before the code. "Mock" means `mock-daemon.ts`; "real daemon" means one started by `seed-demo.sh`. Anything not stated follows the smaller, reversible option and gets a DN entry.

### U0 Spike, pin and scripts (box 100)

Exact's README says nothing about CSP, service workers, CORS, whether the web output is plain static files, or what a production host must run. This item finds out, with evidence, before anything is built on it.

1. In the Exact checkout, read the README, any `AGENTS.md` or `CLAUDE.md`, the `rules/` folder, and `apps/realworld` (a REST app with sign-in, the closest model for HBoard). List what you read in `app/docs/UI_SPIKE.md`.
2. Write `app/scripts/setup.sh` and `.fish`; choose and record the pin; run `bun scripts/exact.mjs setup --check`, then `setup`. Record versions, wall time and disk used.
3. Scaffold `app/ui/` with Exact's `new` command and keep the source files in the repository. Make a one-screen app that calls `GET /v1/status` and shows "signed in" or "signed out". Write `app/scripts/build.sh` that builds the web target and copies the output to `app/dist/` (find the real command and output folder; the README does not state them).
4. Write `dev-proxy.ts`, a first `mock-daemon.ts` and `seed-demo.sh`, and `ui-verify.sh` with the checks you can already run.
5. Answer these in `app/docs/UI_SPIKE.md`, each with the command and an output excerpt, or "not found" with what you tried:

| # | Question |
| --- | --- |
| Q1 | Is the web output plain static files? List them with raw and gzip sizes. |
| Q2 | Does it work mounted under `/app/`, with relative asset URLs? Does a deep path such as `/app/board/r12` work when the server answers `index.html` for it? Path routing or hash routing? |
| Q3 | Served with the exact CSP of section 3, does it run? List every violation. Does it need inline script, `eval`, `wasm-unsafe-eval`, `blob:` or `data:` beyond what the policy allows? |
| Q4 | Same-origin `fetch` with cookies; POST JSON; POST form-encoded; reading the status and a JSON error body; a custom header (`Idempotency-Key`); a timeout; what grant or setting in `app.json` allows it, with the exact syntax. |
| Q5 | Timers and visibility events for polling; a random id; the clipboard. |
| Q6 | Are text nodes plain text by default (no markdown, no auto-links)? Multi-line input; a password-type input; autocomplete control. |
| Q7 | How to write a layout that is master-detail at 1024 px and wider and single-column at 600 px and narrower. |
| Q8 | Accessibility: roles and ARIA attributes available (`aria-pressed`, live regions, labels), focus control, tab order, reduced motion, dark mode. |
| Q9 | What does `exact test web` need on this machine (a browser?), how long does it take, can a test drive a screen against the mock daemon, and is there a headless browser for a CSP load test? |
| Q10 | Cold and warm build time, memory and disk, and the size of the hello bundle. |
| Q11 | Do two builds of the same source and pin give the same file names and hashes? |
| Q12 | Can a self-hosted woff2 font load under `font-src 'self'`? |

6. Write the verdict. **Go** requires: Q1 yes, Q2 yes, Q3 yes without `unsafe-eval` or inline script, Q4 yes. A need for `wasm-unsafe-eval` is not yours to grant: stop and ask (T10). Any other failure is a **no-go**: write the reasons and the options for the owner, choose no other framework yourself, and stop.

Acceptance:

- `app/docs/UI_SPIKE.md` answers Q1 to Q12 with evidence and states the verdict.
- From a clean clone, `app/scripts/setup.sh` then `app/scripts/build.sh` produce `app/dist/` with no manual step.
- Against a real daemon started by `seed-demo.sh`, the proxy serves the hello app under the section 3 headers and the page shows the signed-in or signed-out state correctly. Paste the header block and the page's text.
- Two builds in a row give the same output (or Q11 says what differs).
- `ui-verify.sh` runs the checks available so far and ends with `UI VERIFY OK <n> tests`.

### U1 App shell (box 80)

Build the parts every screen needs, once.

- Source layout in `app/ui/`: the app contract with the route table; a tokens file (section 4); one API module with a single typed function per route in section 3, one `ApiError {status, code, rule, next}`, JSON parsing that cannot throw out of the module, an 8 s timeout, and no automatic retry on any POST; a session store (`signedIn`, `project`, `projects`); the polling engine of section 4; a text module that removes bidi controls and zero-width characters for display; a time module for "12 min ago" with an injectable clock; and one strings file holding all user-visible text.
- Routes: `/app/` (Needs you), `/app/needs/<id>`, `/app/board`, `/app/board/<id>`, `/app/new`, `/app/devices`, `/app/signin`. The project is `?project=<name>`.
- Session probe on start via `GET /v1/status`; the sign-in screen; project switcher fed by `projects[].name`.
- Complete `mock-daemon.ts` with fixtures for every route and every error in section 3, including the four-item Needs you list from the design, a hold, and records in three statuses plus one unknown.
- Write `app/docs/UI_API_REQUESTS.md`: G1 to G5 as formal requests, each with a before and after JSON example for the exact route and acceptance lines the Rust agent can turn into tests. Commit it early; the owner forwards it.

Acceptance:

- Each API function is tested against the mock for success, each documented error, a body that is not JSON, a truncated body, and a timeout. None throws an unhandled error.
- The text module removes U+202E and U+2066 to U+2069 and zero-width characters, and leaves ordinary text, accents, CJK and emoji intact.
- A `Record` with invalid `fields_json` parses to an empty object.
- The sign-in screen shows distinct messages for `bad_secret`, `pair_required`, `source_not_allowed`, 429 with the wait time, and a failed connection; a success leads to Needs you; the secret field is cleared after any attempt.
- A test scans `app/ui` and fails on `localStorage`, `sessionStorage` or `document.cookie`.
- The contrast check on the tokens passes and is part of the gate.

### U2 Needs you (box 80)

The inbox, web and phone.

- Tabs All, Approvals, Holds with counts; cards as in section 4; selection; the Also waiting group (read-only) for `needs_check` and `waiting_spec_rows`; web two-pane at 1024 px and wider, phone single column with the bottom bar at 600 px and narrower; deep link `/app/needs/<id>`; project switching.
- Order is the daemon's order (oldest first); the app does not re-sort.
- Live: the polling engine of section 4 and the Live indicator.
- G1 to G3 fallbacks as listed in section 3.
- Loading, empty, error, slow and stale states.

Acceptance:

- Tab counts equal the data; a tab hides the other kinds; the empty state shows "Nothing needs you right now."
- Select by click, by Enter, and by deep link.
- With G1 absent a card's title is the first line of `summary`, at most 90 characters, sanitised; with G1 present it is `record.title`. With G2 absent no age is shown.
- The polling engine, with a fake clock: polls every 5 s while visible, none while hidden, one at once on becoming visible, backs off to 60 s after errors and resets after a success; a new event triggers exactly one refetch; the Live indicator is green under 15 s, amber after, and the stale banner appears at 30 s.
- An error shows the daemon's `rule` and `next` and a working Retry.
- At 390 px width the layout is single column with the bottom bar; at 1280 px it has two panes. If `exact test web` cannot measure layout, say so in the report and cover it with a structural assertion.

### U3 Detail and decisions (box 100)

The heart of the app: deciding safely.

- Approval detail and hold detail as in section 4. The verifier card needs the record, so it appears only with G1; without it, show the summary and the fingerprint only.
- Approve sends `{decision:"approve", summary_hash}` for the text on screen. Reject requires a non-empty trimmed note and sends `{decision:"decline", summary_hash, note}`.
- Conflicts: 409 `summary_changed` reloads the approval, shows the new text and the banner, and sends nothing more; 409 `already_decided` says so and refreshes; 401 goes to sign-in and returns to the same screen afterwards; 403 `foreign_origin` says to open the app at the daemon's own address; 429 shows the wait; 5xx shows the error with Retry and never auto-retries a decision.
- Hold actions: release at once; reopen and withdraw ask for a reason; withdraw needs a second confirming tap. The target is percent-encoded as one path segment, so `default#r12` becomes `default%23r12` and `team:core` becomes `team%3Acore`.
- After a decision: a polite live-region status, focus moved to it, then "Next item" focused; the list refetches and the next item in daemon order opens.

Acceptance:

- Approve and reject send exactly the bodies above with the displayed hash, and nothing else.
- Reject with an empty or whitespace note is blocked on the client with a visible message and sends no request.
- 409 `summary_changed` produces exactly one request in total, and the new text is on screen with the banner. 409 `already_decided` produces no second request.
- Double activation of Approve sends one request; every action control is disabled while its request is in flight.
- Hold paths and bodies are exact for `#` and `:` targets; withdraw without the second tap sends nothing.
- Escape cancels a reject or a confirm; focus after a decision is on the status message.
- A summary containing `<script>alert(1)</script>`, markdown headings, `[x](http://example.com)` and a right-to-left override renders as literal text, with no link element, and the override removed.
- Reloading at `/app/needs/<id>` restores the same item when it still exists, and shows "This item is no longer waiting" when it does not.

### U4 Board and record detail (box 70)

Read-only view of every record.

- All records from `/v1/board`, grouped by `status`; within a status, newest `updated_at` first. Wide: columns; phone: a list with a status filter. Records and counts per status in the header.
- Record detail at `/app/board/<id>`: parsed fields, links, a hold chip when `hold_json` is set, verdicts from `/v1/records/{id}` (newest first), and steps when G4 exists.
- Render at most 200 records, then a "Show more" control.

Acceptance:

- Fixtures with three known statuses and one unknown: all appear, the unknown last.
- Invalid `fields_json`, `links_json` or `hold_json` renders an empty section, never an error screen.
- 500 records render 200 and a working "Show more".
- A deep link to a record that does not exist shows "This item was not found" with a way back.
- Titles and field values are plain text, sanitised as in section 4.

### U5 New item (box 45)

- The form of section 4, on the web as a page (or a panel) and on the phone as a full screen. Title and Criterion required; the rest under "More options".
- A fresh `Idempotency-Key` per opened form, sent as a header. Keep what the person typed on any error. Show the daemon's `rule` and `next` for 400 `bad_fields` and for 409 errors.
- On success: a confirmation and a link to the Board.

Acceptance:

- Empty title or criterion is blocked on the client with a visible message and sends nothing.
- The request body has the documented fields, with `cited` as one comma-separated string.
- A double submit sends one request; reopening the form uses a new key.
- After a 409 the typed text is still there.

### U6 Devices and pairing (box 45)

This screen depends on the Rust agent's step S5, which may not be on `main`.

- Probe `GET /v1/owner/devices`. A 404 hides the Devices destination everywhere. Build and test the rest against the mock, which has both behaviours, and write in the report that it is unverified against a real daemon if S5 was absent in U8.
- The list, Revoke with a confirming tap, and "Pair another device" as in section 4. The code lives only in memory while the screen is open, with a countdown from `expires_at` if the response has one, else from five minutes.
- Copy uses the clipboard when available and falls back to selecting the text.

Acceptance:

- A 404 from the probe hides the Devices destination; a list answer shows it.
- Revoke sends the documented request only after the confirming tap, and the device shows as revoked after the refetch.
- Leaving the screen discards the code; it is not in any storage and not in the URL.
- The page works with the response shape lacking `expires_at`.

### U7 Accessibility, fonts and budgets (box 60)

- Walk every screen against the accessibility rules of section 4 and fix what fails. Write a test that lists the Tab stops of each screen in order and compares them with the expected reading order.
- Make the fonts decision of section 4. Write `app/docs/UI.md` entries for the choice.
- Put every user-visible string in the one strings file and review it: plain words, sentences under 25 words, no jargon the owner would not use, the daemon's own `rule` and `next` shown verbatim.
- Measure the bundle (raw and gzip) and set budgets in the gate at twice what you measured, so growth is caught.
- Check 320 px width and, as far as the tooling allows, 200 % zoom. State what could not be checked.

Acceptance:

- The contrast check passes for every text and background pair in use, including the amber and red states.
- Every interactive element has an accessible name; no element is reachable only by pointer.
- The Tab-stop test passes on all screens.
- The gate fails if a budget is exceeded or if any built file refers to an external URL (the SVG namespace `http://www.w3.org/2000/svg` is allowed).

### U8 Integration, documentation and report (box 45)

- Real daemon: with `seed-demo.sh`, run these scenarios and assert the effects through `/v1/status` or `hboard status --json`: sign in with the secret; list Needs you; approve one approval; reject another with a note; release a hold; reopen and withdraw another; file a new item; poll events. If U0 found a headless browser, drive them through the built app; otherwise run the app's own API module in Bun against the daemon and say that no real browser was used.
- Headers: through the proxy, or through the daemon when its step S1 is on `main` (`HBOARD_APP_DIR=app/dist`), check that the response headers equal the section 3 constants.
- Record which of G1 to G5 and S1 to S5 were present on `main` at the end, and which fallbacks were therefore used.
- Run `bash scripts/verify.sh` unmodified on the final tree and paste the last lines.
- Write `app/docs/UI.md`: how to set up, build, run and test; the dev loop; how to bump the pin; the app's structure; the test list; known gaps. Append the `## Building the UI` section to `app/README.md` if it exists.

Acceptance:

- Each scenario above passes five times in a row against a fresh seeded daemon.
- The headers match the constants byte for byte.
- `bash scripts/verify.sh` prints `VERIFY OK`, and `bash app/scripts/ui-verify.sh` prints `UI VERIFY OK`, both on the final commit.
- `git status` is clean, no process of yours remains, and the report exists.

## 7 Stop conditions, and what you never do

The run ends at hour 10 or at one of these conditions. Every ending leaves the pushed `wip/` branches, an up-to-date progress file, a clean `git status` and the report.

| Code | Condition | Action |
| --- | --- | --- |
| T1 | U0 ends in a no-go, or Exact cannot be installed and built here within 60 minutes beyond U0's box | Stop. Write the report with the evidence and the options for the owner. Choose no other framework. |
| T2 | `main` is red after your push and the cause is your commit | Revert your commits, run `bash scripts/verify.sh`, push. If it is red for Rust reasons you did not cause, leave it and say so. |
| T3 | The same failure survives three different fixes, or an item passes twice its box | Blocked protocol (section 2), next item that does not depend on it. |
| T4 | Free disk below 5 GB after cleaning Exact's build output | Stop and hand off. |
| T5 | An item needs a locked step, a change under `crates/`, a Rust dependency, a secret, a network service other than crates.io, GitHub and the npm registry for Bun, or a paid API | Skip it, write the reason in the progress file, next item. |
| T6 | This order contradicts the repository's documents or the Rust agent's work | The code on `main` wins for what the daemon does; this order wins for sequence and rules. If that does not settle it, skip the item and record it. |
| T7 | The current time is at or past the target end | Hand-off (section 8). |
| T8 | The queue is exhausted before hour 10 | The extra rounds at the end of section 5. |
| T9 | Tooling is dead: `git`, `bun` or `cargo` unusable, or pushes failing for 30 minutes | Keep local commits, write the report locally, stop. |
| T10 | A choice would weaken security: a CSP wider than the one in section 3 (including `unsafe-eval`, `wasm-unsafe-eval`, inline script or any external origin), CORS, a secret held in script or storage, the UI cookie read from script, agent-written text rendered as markup | Do not choose. Write `app/app/docs/UI_BLOCKED_<ID>.md` with the options and what each would allow, then move on. |

### Never

- Edit `crates/`, any `Cargo` file, `scripts/verify.*`, the daemon's behaviour, or any Rust agent file outside the rows of the ownership table in section 1. Never add CORS or any server-side change "just to make the app work"; write an API request.
- Add a dependency: a Rust crate, an npm package, a vendored script, a font loaded from a CDN, or a download from any host other than crates.io, GitHub, and the npm registry for Bun. Bun scripts use only Bun's built-ins. Exact's own dependencies are Exact's.
- Use another framework, or hand-write a replacement UI, if Exact fails U0. That is the owner's decision.
- Build or run any native target of Exact (iOS, macOS, Android, Linux, Windows, tvOS, watchOS) or install Xcode, an Android SDK or an emulator.
- Start S7 to S10 in any form: no web manifest, no service worker, no push, no install prompt.
- Commit `app/.exact/`, `app/dist/`, `app/.work/`, fonts without their license file, or any build output.
- Run Exact's dev server against a daemon with credentials, or send the UI cookie or the secret to any origin other than the page's own.
- Touch the real `~/.hboard` or port 7878, bind a non-loopback interface, or contact any service other than the ones listed.
- Put a real secret (the contents of `ui-secret`, a role token, a pairing code) in a fixture, a log, a commit, a test snapshot, a screenshot or the report. Fixtures use obvious fakes.
- Force-push, rewrite pushed history, move or delete a tag, or `git reset --hard` anything pushed.
- Weaken, delete or skip a test to make something pass. A skipped test needs a reason string and a line in the report.
- Write "tested", "works" or "fixed" about anything you did not run. Never claim a result on a phone, in Safari, in Chrome or on any real device: name the browser and version you actually used, or say none was available.
- Choose a licence, publish a package, create a release or a GitHub Action, change repository settings.

## 8 The report, and what the owner does next

Write `app/docs/UI_REPORT.md` with the same seven parts as every report, and keep `app/docs/UI_PROGRESS.md` current throughout.

1. **Done.** One table: ID, commit, tests added, minutes. Items merged, parked on `wip/`, skipped.
2. **Evidence.** The last `UI VERIFY OK` and `VERIFY OK` lines; the U0 verdict; the pin and its date; the bundle sizes against the budgets; the real-daemon scenario results, five runs; the header comparison.
3. **Test matrix.** Per item, the tests added and their layer: unit, screen, mock, real daemon.
4. **Not tested.** Everything that needs a real phone, a real browser you did not run, a second machine, a tailnet, a screen reader, 200 % zoom if the tooling could not do it, and the daemon features that were not on `main`. Never empty on honest work.
5. **Decisions.** Every DN-U entry with its reason in one line.
6. **Deviations.** Every departure from this order and every skipped test.
7. **Next step.** The one thing the owner should do first, then the next two.

**Claims check.** For every sentence in the report that says something was built, fixed, removed or documented, verify it against `git show --stat <commit>` or by opening the file, and list the check at the end of the report, one line per claim with the command. A claim you cannot verify is deleted or moved to Not tested.

Then two short additions: Blocked and skipped (ID, reason, branch, `UI_BLOCKED_<ID>.md`), and the API requests still open, copied from `app/docs/UI_API_REQUESTS.md` with their state.

**Owner's first 30 minutes** (fish), with what each should print:

```fish
git pull --ff-only
cat app/docs/UI_REPORT.md
head -60 app/docs/UI_SPIKE.md
bash app/scripts/setup.sh
bash app/scripts/ui-verify.sh
bash scripts/verify.sh
cargo build -q
bash app/scripts/seed-demo.sh
```

The last command prints a URL and the proxy address. Open the proxy address in a desktop browser, sign in with the secret it prints, and narrow the window to phone width. Then forward `app/docs/UI_API_REQUESTS.md` to the Rust agent. A look from a real phone is still the owner's, and needs the Rust agent's S4 and S5 merged and the daemon listening on a tailnet address.
