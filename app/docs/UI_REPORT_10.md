# UI order 10 report

Branch `ui/settings-agents`. Work is only under `app/`. `crates/` and migrations were not edited. During the order `origin/main` moved from `9f41c12` (KC12) to `e6ea433` (W13, docs only) and then to `15741b2` (DN-91, needs-you parses each `created_at` once). DN-91 does not touch `app/` and its message says the JSON bytes stay the same. The branch was rebased onto `15741b2` before this report. The commit to merge is the tip of `ui/settings-agents` (this report is the last commit). The Chrome checks used a daemon built at `9f41c12`. `bash scripts/verify.sh` was run again after the rebase.

Chrome is the browser from `app/scripts/exact-env.sh` (`/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`, 158.0.8127.107). The redirect was also opened in the T3 preview browser. No fixed port. Each `e2e-ui.sh` run starts and stops its own daemon.

## What was built

Navigation is one list, in order: Needs you, Board, Agents, Settings. Agents is omitted only when `GET /v1/agents` returns 404. A 500 or a connection failure still shows the entry. The project selector stays above that list. Settings links to `/settings/account`. `/settings` replaces itself with Account. `/devices` rewrites to `/settings/devices` and keeps `?project=`, including the signed-out `next` parameter. `/new` is unchanged.

Sign out lives on Account and is the first control there. From any screen the path is Settings, then Sign out. That is two taps. There is no separate sign-out control in the bar. A bar control would be a second way, and the Settings entry already meets the two-tap limit.

The Board header has a primary link labelled with the existing `newItem` string ("New item"), `testId` `new-item`, `display="flex"` (Exact rejects `inline-flex`). It goes to `/new`. After a successful filing the form returns to the Board with `created=1` and, when the reply has `record_id`, `&item=<record_id>`. The new row gets an accent wash and the text "Item created." Missing `record_id` still returns to the Board and shows that sentence, without a row highlight. No daemon change was required.

Settings sub-routes, each with the same loading, retry, and sign-in behaviour as the older screens:

- Account (`/settings/account`): sign out, then "This browser is signed in. The daemon does not say which device this is."
- Devices (`/settings/devices`): the existing Devices screen, heading "Devices". Hidden when `session.devices` is false. A 404 shows "Device management is unavailable."
- Projects (`/settings/projects`): name, engine adapter, content adapters. `config_dir` and `db_path` render only when they are non-null and non-empty.
- Network (`/settings/network`): listen, public URL, whether other devices can reach the daemon, and the origin a phone must use (public URL, otherwise listen). Read only.
- Timing (`/settings/timing`): the sentence "Not available from this daemon." No invented numbers.
- About (`/settings/about`): version, commit, schema, app source, and uptime from `started_at`. If about fails and settings works, versions come from settings and source and uptime stay "unknown".

Storage, backup, and Notifications are omitted. Appearance is omitted: `app.forma` is one `scheme=fixed` palette, and a device-local scheme would need storage that `check-source.ts` forbids.

Agents (`/agents`) follows the selected project. Roles come first: name, title, description as text, tools, reads, writes, "independent of X" when set, live session count, and the health flags as the words "Missing description" and "No live session". Identities list id, machines (name, last seen, "Revoked" when `revoked_at` is set), and one row per project with that role's sessions (harness, model, model family, machine, started, last seen, health as Active, Quiet, or At risk, with the existing wash plus the word). One line states the quiet window: "A session is quiet after 20 min without a call." when `quiet_after_secs` is 1200. Empty states cover no roles and no identities. Every daemon string is text. Keys are indexes, so a hostile id is not a test id. The page has no button that changes daemon state. A visible agents route reloads every 10 seconds.

The identity card already loops `identity.projects`, so a later project column is another row. An empty slot `identity-status-<index>` is reserved for a later loop-status line. Loop state is not rendered.

Timestamps accept RFC 3339 and epoch seconds, including an epoch string. Anything else is the word "unknown". The parsers do not throw.

The mock serves the three routes for every world, including empty, crowded, hostile, and degraded. A role bearer with no owner cookie gets 403 `wrong_credential` on those three routes before the generic 401. Worlds write hostile and multilingual role files (clipped to 400 code points) and join extra sessions: a reviewer on hostile and multilingual, five extra builder sessions plus a revoked planner on crowded, and a reviewer on the demo seed.

## Real daemon responses

Captured from a throwaway daemon started by `bash app/scripts/seed-demo.sh` (loopback port assigned by the OS, `HBOARD_APP_DIR` set to `app/dist`). Binary commit string `9f41c12`. Owner cookie. The same shapes were what the Chrome checks read.

`GET /v1/settings` 200:

```json
{"editable":false,"listen":"127.0.0.1:55111","public_url":null,"listen_all_interfaces":false,"data_dir":"<daemon home>/.hboard","daemon_config":"<daemon home>/.hboard/daemon.yaml","projects":[{"name":"default","engine_adapter":"sqlite","content_adapters":["sqlite"],"config_dir":null,"db_path":null}],"versions":{"binary_version":"0.1.0","commit":"9f41c12","schema_version":9}}
```

`GET /v1/about` 200:

```json
{"versions":{"binary_version":"0.1.0","commit":"9f41c12","schema_version":9},"started_at":1796235807,"app_source":"dir"}
```

`GET /v1/agents?project=default` 200: `project` `default`, `quiet_after_secs` 1200, three roles (builder, planner, reviewer). Title equals the role name. Reviewer `independent_of` is `builder`. Planner health is `no_live_session: true`. Two identities (`builder-ui-demo`, `reviewer-ui-demo-reviewer`), each with one project row and one session. Session health on this fresh daemon is `active`. Machine `created_at` is RFC 3339 (`2026-12-02T18:23:27Z`). No token, hash, or UI secret in any of the three bodies.

A role bearer (`hboard token create --role builder`, `Authorization: Bearer`) gets 403 on all three:

```json
{"error":{"code":"wrong_credential","next":"Use the right credential type for the endpoint.","rule":"That credential is not valid on this endpoint."},"ok":false}
```

The body does not contain the token. The probe token was revoked afterwards.

Differences from the PL-02 and PL-03 examples, where the daemon wins:

- `schema_version` is 9, not 7.
- A role with no title comes back with `title` equal to `name`.
- Live `created_at` is RFC 3339. The documented fixture used an epoch string. The UI parses both. The mock still includes an epoch string.
- `config_dir` and `db_path` are null when the path is outside the daemon data directory. The demo database lives in the project directory, so `db_path` is null.
- There is no `stale` field and no timing object.
- `app_source` is `dir` when `HBOARD_APP_DIR` points at a directory (seed-demo and the world fixtures both do this). `dist` and `placeholder` are the embedded bundle, from `crates/hboard/src/app.rs`. `started_at` is epoch seconds.
- The agents object did not grow extra fields beyond the shape in the order. Identities already carry a `projects` array, which is the room a later multi-project column needs.

Degraded worlds do not fail these three routes. An unfaulted `GET` returns 200. `check-settings.ts` and `check-agents.ts` log that, then make the browser answer 404, and the screen shows "This information is unavailable."

A real empty world still has the three example roles (the daemon rejects a project with no roles) and zero identities. The "no roles" empty state is covered by the mock and by `agents.test.ts`. Real sessions observed in solo-day, crowded, hostile, and the demo seed are `active`. Quiet and at-risk are covered by the unit tests and the mock, not by aging a sqlite clock. Crowded's seventh identity is the revoked planner.

## Acceptance

1. Old links. Signed-in and signed-out `/devices?project=default` land on Settings Devices, and `/new` still opens the form.

   `bash app/scripts/e2e-ui.sh settings solo-day` prints `{"world":"solo-day","settings":true,"redirect":true,"signOut":true,"commit":"9f41c12"}`. The same line with that world's name is printed for hostile, degraded, and overnight. The check visits `/app/devices?project=default`, expects pathname `/app/settings/devices` and `project=default`, then signs out. A second browser context opens `/app/devices?project=default`, signs in, and lands on `/app/settings/devices?project=default`. The DOM does not contain the UI secret.

   T3 preview, after `preview_status` (no tab) and `preview_open` on the seed-demo proxy: a signed-out open of `/app/devices?project=default` stopped at `/app/signin?next=%2Fsettings%2Fdevices%3Fproject%3Ddefault`. After sign-in the URL was `/app/settings/devices?project=default` with heading Devices. Opening `/app/devices?project=default` again while signed in landed on `/app/settings/devices?project=default`. The preview tab was closed.

   Contract tests, inside `ui-verify.sh`: "an old devices link opens Settings Devices", "the new item form stays on /new", "a signed-out devices link comes back to Settings Devices". `5 passed, 0 failed`.

   `bash app/scripts/e2e-ui.sh forms` exits 0, including `{"scenario":"offline, double submit, cited items and idempotency after reload","created":1,"cited":2,"shortViewportReachable":true}`.

2. The Board New item control is visible and at least 44 px at 160, 320, 768, and 1280.

   `bash app/scripts/e2e-ui.sh layout solo-day 160`, then the same for 320, 768, and 1280, plus hostile 160 and degraded 160. Every one of those board screens reports `New item` at 98×44 with `viewport` true, `scrollWidth` equal to the viewport, `clippedText` `[]`, and `small` `[]`. At 160 the four nav links are 90×44, 62×44, 68×44, and 75×44, all in the viewport. At 1280 they are the left rail, each 224×44. `check-settings.ts` also asserts the `new-item` box is at least 44 px tall and inside the viewport at each of those four widths.

3. Settings sections render with real daemon data in solo-day, overnight, and hostile, with no horizontal scroll at 160 px and no clipped text.

   The settings command in item 1 covers solo-day, overnight, and hostile (and degraded). It walks account, projects, network, timing, and about at 160, 320, 768, and 1280, and `fits()` requires `scrollWidth` within 1 px of the viewport and no clipped text. Projects show the project name, network shows the listen address, timing shows "Not available from this daemon.", about shows the commit. Layout JSON for `settings-account`, `settings-projects`, `settings-network`, `settings-timing`, and `settings-about` at those widths has `scrollWidth` equal to the viewport and `clippedText` `[]`.

4. The Devices checks that existed before pass from the new location.

   `check-settings.ts` pairs a second device ("Other device"), revokes that card, expects "Revoked" inside the card, opens Pair another device, checks the URL has no `code=`, and checks Cancel removes `#pairing-link`. Revoking the signed-in device ends the session, so the check does not revoke that one. Those steps are inside the settings runs that printed `settings: true`.

   `ui-verify.sh` runs `check-web.ts` and prints `Device feature detection, revoke confirmation and ephemeral pairing checks passed.` The devices screen in that mock run is reached from `/app/devices`, which redirects.

   `bash app/scripts/e2e-ui.sh lifecycle` exits 0. It prints `{"scenario":"reload and sign-in return","paths":7}` (the `/app/devices` path is expected to land on `/app/settings/devices`) and `{"scenario":"sign-out","sameDeviceTabSignedOut":true}` (Settings, then Sign out, from the Board).

5. Agents shows roles, identities, and sessions for solo-day and crowded. Empty shows an empty state. Degraded shows the unavailable message. Hostile stays inside its container.

   `bash app/scripts/e2e-ui.sh agents solo-day` prints `{"world":"solo-day","roles":3,"identities":1,"quiet":1200}`.

   `bash app/scripts/e2e-ui.sh agents crowded` prints `{"world":"crowded","roles":3,"identities":7,"quiet":1200}`.

   `bash app/scripts/e2e-ui.sh agents empty` prints `{"world":"empty","roles":3,"identities":0,"quiet":1200}`. The page shows the no-identities sentence. The three roles are the example roles, so the screen is not an error state.

   `bash app/scripts/e2e-ui.sh agents degraded` logs an unfaulted 200, then prints `{"world":"degraded","roles":3,"identities":1,"quiet":1200}` after the check has forced 404 and seen "This information is unavailable." Scroll width at 160 is at most 161.

   `bash app/scripts/e2e-ui.sh agents hostile` prints `{"world":"hostile","roles":3,"identities":2,"quiet":1200}`. The canary string is present as text, `img[onerror]` count is 0, and `window.canary` is unset. Layout hostile 160 for the agents screen has `scrollWidth` 160 and `clippedText` `[]`. The success page has zero buttons.

6. No secret in the DOM of the new screens. A role bearer cannot read the three routes.

   `check-agents.ts` reads the owner page first, then creates a role token and expects 403 `wrong_credential` on settings, about, and agents. The response body and `page.content()` do not contain the token, and the page does not contain the UI secret. That check passed for solo-day, crowded, empty, degraded, and hostile. The live probe above got the same 403 from the seed-demo daemon. The unit test "a role bearer is refused the owner info routes" passed. The mock returns that 403 before the generic missing-cookie 401.

7. Gates.

   `env -u FORCE_COLOR bash app/scripts/ui-verify.sh` prints `UI VERIFY OK 66 tests`. The log is `5 passed, 0 failed` and `40 pass` / `0 fail`, and the script adds 21. `origin/main` has 1 contract test. This branch adds 4 contract tests and 8 bun tests (`settings.test.ts` 4, `agents.test.ts` 4). The same script on that base prints 54. 66 is twelve higher.

   `bash scripts/verify.sh` from the repository root, after the rebase onto `15741b2`, prints:

   ```
   == build + cargo test --workspace
      tests: 395 passed, 0 failed
   == H1 failpoint pass: cargo test -p hboard --features failpoints
      failpoint pass: 356 passed, 0 failed
   == cargo fmt --check
   == cargo clippy --workspace --all-targets -- -D warnings
   == cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
   == dependency rules
   == daemon --check on the shipped example configuration
   == probe-shim.sh against a throwaway daemon (temp HOME, port 0)
   == no leftover hboard daemon from this run
   == no leftover s2_up binary copies
   VERIFY OK 751 tests (default 395 + failpoint 356)
   ```

Layout also ran degraded at 160. The hold screen logs `{"world":"degraded","width":160,"screen":"hold","notRun":"fixture has no matching row"}` because that world has `holds: 0`. The process still exits 0. `check-layout.ts` fails only on width violations. That is the empty fixture, not a layout failure.

`check-layout.ts` records computed-style contrast for every screen it opens. Those arrays were empty on the runs above. The pixel sampler in `pixel-contrast.ts` still runs only for inbox, approval, and hold, and only when `--pixels` is passed. This order did not pass `--pixels` and did not widen that filter.

## Requests

Appended to `app/docs/UI_API_REQUESTS.md`. Earlier entries were not rewritten.

- UI-10 Effective timing. `GET /v1/settings` should add inactivity, lease, and approval TTL with `source` `default` or `file`. The Timing page stays the unavailable sentence until then.
- UI-10 This device. `GET /v1/owner/devices` should set `current: true` on at most one row. Account keeps the "daemon does not say" sentence until then.
- UI-10 Sign out other devices. One `POST /v1/owner/devices/revoke-others` that returns revoked ids and no tokens. Account omits the control until the route exists. Doing it as N revoke calls from the browser was rejected.

No highlight request. The create reply already includes `record_id`.

## Findings

No new finding. The last entry in `app/docs/UI_FINDINGS.md` is still U-011. Schema 9, default titles, null paths, and `app_source: "dir"` match the daemon and are recorded above rather than filed as bugs.

## What this order did not do

- Timing values. The daemon does not return them. The page says they are not available, and the request above asks for the effective values with their source.
- Appearance. `app.forma` has a single fixed light scheme. A second scheme is not a one-line palette change, and storing a choice on the device would fail the source-storage check.
- Storage, backup, and Notifications. No daemon data. The sections are absent, not placeholders.
- "Sign out all other devices" and a named current device. Requests filed. Not built.
- Loop state, and a project column beyond the project rows the daemon already returns. The identity card can take another project row and a status line. Neither is rendered.
- A zero-role project on a real daemon. The daemon refuses to start one. The empty world shows the example roles and the no-identities sentence.
- Quiet and at-risk sessions on a real daemon. Fresh joins are active. The mock and the unit tests cover the other two health words.
- Regenerating `app/dist` for a Rust test. The UI build refreshed `app/dist` for these checks. `app/dist` stays gitignored.

## Checks that were run

| Command | Result |
| --- | --- |
| `env -u FORCE_COLOR bash app/scripts/ui-verify.sh` | `UI VERIFY OK 66 tests` |
| `bash scripts/verify.sh` | `VERIFY OK 751 tests (default 395 + failpoint 356)` |
| `bash app/scripts/e2e-ui.sh settings` for solo-day, hostile, degraded, overnight | `settings`, `redirect`, and `signOut` true |
| `bash app/scripts/e2e-ui.sh agents` for solo-day, crowded, empty, degraded, hostile | exit 0, counts above |
| `bash app/scripts/e2e-ui.sh layout` solo-day 160, 320, 768, 1280; hostile 160; degraded 160 | exit 0, scrollWidth equals the viewport |
| `bash app/scripts/e2e-ui.sh lifecycle` | exit 0 |
| `bash app/scripts/e2e-ui.sh forms` | exit 0 |
| T3 preview of `/app/devices?project=default` | signed out and signed in both end on Settings Devices |
