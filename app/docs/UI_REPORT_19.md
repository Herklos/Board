# UI order 19 · Stuck sessions could not load, and the double "Item created." match

Branch `ui/stuck-unknown`. Work is only under `app/`. `crates/` was not edited.

## Base

`git fetch` found `origin/main` at `2ed1ec4` (WO-31). It contains neither
`origin/ui/merge-loop-org` (`518d7bf`) nor `origin/ui/withdraw-timeout`
(`539ec61`). So the second case applied: the branch starts from
`origin/ui/merge-loop-org` and merges `origin/ui/withdraw-timeout` into it
(merge commit `e82d34c`, no conflicts).

While this order ran, `origin/main` moved to `c29cf99`. It now has both UI
branches (`fb851ec`, `279f440`), WO-32 (`a9ae501`, doctor only) and docs. Its
`app/` tree is identical to this branch's base `e82d34c`, and
`git merge-tree --write-tree` with this branch is clean. Against a daemon
built from `c29cf99`, `seed-demo.sh --check-direct` and `e2e-ui.sh agents
unreadable` were run again. Both exited 0.

## Stuck sessions: three states

`GET /v1/needs-you` sends `stuck_sessions` in three states
(`docs/LOOP_UI_CONTRACT.md`, DN-104). The inbox view-model now tells them apart.
`presentInbox` in `app/ui/inbox.ts` returns `stuckUnknown: inbox.stuck_sessions === null`
beside `stuckSessions`. The `Inbox` type in `app/ui/api.ts` is now
`stuck_sessions?: unknown[] | null`, and the Contract's `Inbox` shape has
`stuckUnknown: bool`.

| Daemon sends | Needs you shows |
| --- | --- |
| key absent (older daemon) | As before: no stuck-sessions section, no notice. The empty-inbox text shows when there are no approvals or holds. |
| `[]` | As before: no stuck-sessions section, no notice. The empty-inbox text shows when there are no approvals or holds. |
| `null` | A plain notice, "Could not load stuck sessions." (`role="status"`, `data-testid="stuck-sessions-unknown"`), in an amber card where the stuck-sessions section goes, with a **Retry** button (`stuck-sessions-retry`). The empty-inbox text ("Nothing needs you right now.") is not shown, even when there are no approvals or holds. Approvals, holds and the "Also waiting" list that did load show as usual. |
| a non-empty list | As before: the Stuck sessions section. |

Retry calls the screen's existing `retryInbox` action, the same one the
"Could not load Needs you." card uses. It refreshes the `inbox` source, so it
makes the same `GET /v1/needs-you` request and adds no new request path. The
notice is always in the page flow. It does not sit behind a hover or a tooltip.

### Malformed values

`presentStuckSessions` is unchanged. Today it returns `[]` for any value that
is not an array (a string, an object, a number, and also `null`). Inside an
array it drops rows that are not objects, do not have `kind: "stuck_session"`, or do
not have a non-empty string `id`. Only the exact value `null` sets
`stuckUnknown`. A malformed value (`"bad"`, `{}`, `3`, `[null]`) still shows no
stuck sessions and no notice, as before. The new unit test pins this.

## Which checks cover `null`

The daemon returns `null` only under the `stuck_sessions_read` failpoint
(`--features failpoints`). `seed-demo.sh` builds without features, and this order did
not add that build. So **the `null` state is covered by the mock and by
intercepted responses only, never by a real daemon that failed to read**.

- Contract test (`app/ui/app.test.contract`): "Needs you says stuck sessions
  could not load" expects the notice text and the Retry button. The existing
  stuck-session test now passes `"stuckUnknown":false`, because the shape
  requires the field.
- Bun unit (`scripts/inbox.test.ts`): absent key, `[]` and `null` give
  `stuckUnknown` false, false and true. Four malformed values give false. A hold
  still shows next to `null`.
- Bun unit (`scripts/agents.test.ts`): the mock's new `unreadable` world sends
  `stuck_sessions: null` as the last key, with its approvals and hold. Every
  other world sends a list or no key.
- `check-loop.ts` → `checkStuckUnknownAccessibility` (mock `unreadable` world)
  at 160, 320, 768 and 1280 px: the notice is a visible `role="status"`
  with the exact text. The empty-inbox text and the stuck section are absent.
  Approval `a0` and hold `default#r1` still show. Retry is reachable by Tab,
  shows `:focus-visible`, is at least 44 × 44 px, and Enter makes one more
  `GET /v1/needs-you`. No horizontal scroll. The overnight and hostile runs
  now also assert that the notice is absent.
- `check-agents.ts` (real daemon, intercepted inbox): every world asserts the
  daemon sent a list and that the notice is absent. In the `unreadable` world
  (3 records, no approvals or holds) it first shows the real `[]` with the
  empty-inbox text. It then serves the real body with `stuck_sessions: null`:
  the notice is shown with `role="status"`, the empty-inbox text and stuck
  section are hidden, and the notice stays visible with no scroll at 160, 320,
  768 and 1280 px. Retry, answered with `[]`, removes the notice and brings
  the empty-inbox text back. Without the key, there is no notice and the
  empty-inbox text shows.
- `check-layout.ts`: on the inbox screen, `--mock-loop` in the `unreadable` world
  overlays `stuck_sessions: null` on the real inbox. It waits for the notice,
  checks `role="status"`, and asserts there is no empty-inbox text. Every other world and
  mode asserts the notice is absent. At 160, 320, 768 and 1280 px it found no
  overflow, no target smaller than 44 px, no contrast failure, no clipped text
  and no page errors.

The real-daemon checks for `[]` (`check-loop-real.ts` before the stuck event,
`check-agents.ts` in all worlds) and for a non-empty list (`check-loop-real.ts`
with the real Claude Code stop hook) are unchanged and passed.

## Double "Item created." match

`check-forms.ts` (line 90) and `check-web.ts` (lines 351 and 356) now wait on
`page.getByTestId('created-status')` and assert its `innerText` is
`Item created.`, as `check-real-ui.ts` has done since UI-18. A grep of `app/scripts`
finds no other `getByText('Item created.'`.

| Check | Locator | Runs | Passed |
| --- | --- | --- | --- |
| `check-forms.ts` (real daemon) | old `getByText('Item created.', { exact: true })` | 3 | 2 (run 3: strict mode violation, resolved to 2 elements) |
| `check-forms.ts` (real daemon) | `created-status` | 5 alone + 1 in the gate | 6 |
| `check-web.ts dist` (mock) | `created-status` | 5 alone + 1 in `ui-verify.sh` | 6 |

## Verification

Daemon built from a clean `origin/main` checkout at `2ed1ec4`
(`cargo build -p hboard`, `HBOARD_BIN` pointed at it). App built from this branch.

- `env -u FORCE_COLOR bash app/scripts/ui-verify.sh`: `UI VERIFY OK 79 tests`
  (`8 passed, 0 failed` Contract, `50 pass` Bun, 21 browser checks). UI-17 had 77:
  one new contract test and one new Bun test.
- `bash app/scripts/seed-demo.sh --check-direct`: exit 0. It printed approvals,
  holds, `CLI pairing, device-cookie Board and Devices access, and CLI
  revocation passed.` and `Chrome 158.0.8127.107: real sign-in, inbox, approve,
  reject, release, reopen, withdraw, file and polling passed.`
- `bash app/scripts/e2e-ui.sh <scenario>`, real daemon, 4 at a time, all exit 0
  (71 runs):
  - `world`, `agents`, `settings` in solo-day, hostile, degraded, many-projects
    and unreadable, plus `agents empty` (16);
  - `layout <world> 0 agents --assert-width` in solo-day, hostile, degraded,
    unreadable, plus `layout empty 0 inbox --assert-width` (5);
  - `layout hostile` and `layout unreadable` `<w> inbox --assert-width --mock-loop`
    at 160, 320, 768 and 1280, plus degraded and solo-day at 160 and 1280 (12);
  - `layout solo-day <w> approval` and `layout many-projects <w>
    {shared-approval, shared-document, settings-projects, agents}`, each
    `--assert-width` at 160, 320, 768 and 1280 (20);
  - `loop`, `loop-real`, `lifecycle`, `sessions`, `hiddentab`, `retention`,
    `faults`, `decisions`, `speed`, `arrivals`, `nodes`, `corpus`, `aged`,
    `appearance`, `planning`, `planning org-sharing`, `forms` (17);
  - `bash app/scripts/probe-exact-network.sh` (1).
- `live`, run alone afterwards: exit 0, 240 ticks over 1204 s, median delay
  1795 ms, max 3817 ms, none over 5 s, `caughtUp: true`, no cursor gaps or
  repeats across 1439 events, no errors.

That is 74 of 74 runs passed, counting `ui-verify.sh`, `seed-demo.sh` and `live`.

No check was removed or weakened, and no timeout changed.

## Daemon requests

None. `UI_API_REQUESTS.md` is unchanged.

## Branch

`ui/stuck-unknown`. Code commit `8e3c7a5`. This report is in the commit after it, the tip of the pushed branch.
