# UI order 18 · Withdraw item timeout in the real-daemon check

Branch `ui/withdraw-timeout`, based on `origin/main` at `a7f8a3d`. Work is only
under `app/`. `crates/` was not edited.

## Result

The timeout is not a daemon bug and not an app bug. It is in the check. The
check assumed that a reopened item keeps its hold. W10-1 (`ca8b0f8`, DN-38)
changed that on purpose, so the check has failed on every commit since
`ca8b0f8`. UI-10 and UI-11 never ran this script, so nobody saw it.

The Withdraw failure hid two more check failures, both from UI-10. They were
fixed in the same branch:

| # | Phase | First failing commit | Cause | Owner |
| --- | --- | --- | --- | --- |
| 1 | withdraw | `ca8b0f8` W10-1 | Reopen now closes the hold. After the reload the selected hold is gone, so there is no Withdraw button. | check (`check-real-ui.ts`) |
| 2 | file | `f7cd99d` UI-10 merge (`58da9b9` adds the row marker, `1fa01db` routes the check through Board) | The new Board row repeats "Item created.", so `getByText('Item created.')` matches 2 elements and fails in strict mode. | check (`check-real-ui.ts`) |
| 3 | pairing and revocation | `f7cd99d` UI-10 merge (`58da9b9` moves Devices under Settings) | `check-pairing.ts` looks for a top-level Devices link that no longer exists. | check (`check-pairing.ts`) |

With all three fixes, `bash app/scripts/seed-demo.sh --check-direct` passed
5 of 5 runs on `a7f8a3d` and 3 of 3 runs from the pushed branch.

## Step 1: reproduction on `a7f8a3d`, with no timeout raised

The daemon was built with `cargo build --locked -p hboard` (debug, no
features), the same build `seed-demo.sh` expects. The app was built with
`bash app/scripts/build.sh`. Exact pin `ee29a95e6`, Chrome 158.0.8127.107,
Bun 1.4.2.

```
Real hold expansions and record steps passed, including absent-field fallbacks.
Real UI check failed during withdraw.
TimeoutError: click: Timeout 7000ms exceeded.
  - waiting for getByRole('button', { name: 'Withdraw item', exact: true })
```

A scratch copy of `check-real-ui.ts` logged the reopen reply, the daemon's
record and needs-you bodies, the page, and the daemon log at the timeout. The
timeouts were left unchanged. Exact bytes (other approvals and steps trimmed
only where marked):

- `POST /v1/holds/default%23rec-21f50b665be4502d/reopen?project=default` → `200`
  `{"action":"reopen","ok":true,"result":{"reason":"Start a fresh run","record_id":"default#rec-21f50b665be4502d","run_id":"run-f8f654703b2623e3"},"target":"default#rec-21f50b665be4502d"}`
- URL before and after the reload:
  `/app/needs/hold%3Adefault%23rec-21f50b665be4502d?project=default`
- `GET /v1/records/default%23rec-21f50b665be4502d` → `200`, record
  `"hold_json":null,"status":"open","run_id":"run-f8f654703b2623e3","version":3`.
  The old run's `gate:human.approve` step is `cancelled`. A new
  `builder.implement` step is `queued` on the new run.
- `GET /v1/needs-you` → `200`, `"holds"` holds one row only:
  `[{"reason":"approval_rejected:Revisit the test criterion","record":{"id":"default#rec-5b6e9b81a0335cca","kind":"task","status":"open","title":"Decline the demo item","workflow":"ui-demo-review"},"since":"2026-12-03T12:48:51Z","target":"default#rec-5b6e9b81a0335cca","who":"person"}]`
- Page text at the timeout (the whole body):
  `HBoard / default / Needs you Board Roadmap Releases Product Agents Settings / Needs you / Live / All 2 / Approvals 1 / Holds 1 / APPROVAL Just now Review the dated demo item Confirm the demo review criteria / HOLD Just now Decline the demo item approval_rejected:Revisit the test criterion / This item is no longer waiting.`
- Daemon log: startup lines, then `join` ×2, then four `claim_next` and
  `submit` pairs, `claim_next`, and `request_approval`, all `"ok":true`. No
  warning or error line. The owner HTTP routes do not log.

The app did what the contract says. The route still names the reopened hold.
That hold is no longer in needs-you, so the detail pane shows `itemGone`
("This item is no longer waiting.") and has no decision controls. `Withdraw
item` only exists inside the controls of a held item.

## Step 2: bisect

UI_REPORT_10 and UI_REPORT_11 do not record a passing run of this script.
UI-10 started a plain `seed-demo.sh` to capture response shapes. UI-11 ran
`e2e-ui.sh planning|settings|agents`. Neither ran `--check` or
`--check-direct`, so there was no passing anchor in the requested range. The
first failing commit is before it.

Each commit was checked out in a scratch worktree. The daemon was built from
that commit with `cargo build --locked -p hboard`, the app with that commit's
`build.sh`, and the commit's own unmodified `seed-demo.sh --check-direct` ran
N times:

| Commit | What | Runs | Result |
| --- | --- | --- | --- |
| `c3dc1d4` | parent of W10-1 | 5 | 5 pass (whole script, exit 0) |
| `ca8b0f8` | W10-1: clear holds when a record is reopened or withdrawn | 5 | 5 fail, withdraw, `Withdraw item` |
| `f7cd99d` | UI-10 merge | 3 | 3 fail, withdraw, `Withdraw item` |
| `24c9b84` | UI-11 merge | 3 | 3 fail, withdraw, `Withdraw item` |
| `0c04ee0` | N7 | 3 | 3 fail, withdraw, `Withdraw item` |
| `d601ce9` | N7 follow-up | 3 | 3 fail, withdraw, `Withdraw item` |
| `c93b705` | WO-25 | 3 | 3 fail, withdraw, `Withdraw item` |
| `a7f8a3d` | WO-24, `origin/main` | 3 + 1 + 1 diagnostic | 5 fail, withdraw, `Withdraw item` |

No commit was skipped. Every commit built. The result never varied: 33
failing runs and 5 passing runs, none flaky. The pair `c3dc1d4` and `ca8b0f8`
is a daemon-only change. `git diff --stat c3dc1d4 ca8b0f8 -- app examples` is
empty, and W10-1 touches only `crates/hboard-core/src/engine/machine.rs`,
tests, and `docs/DECISIONS.md`. The check, app, workflows, and timings were
identical across that pair.

A reverse swap was also tried: the `c3dc1d4` daemon with the `a7f8a3d` app and
check. It could not run, for an unrelated reason. The old daemon refuses the
newer example workflows (`E-CFG-019: unknown guard 'links_resolve'` in
`workflows/roadmap-change.yaml`), and `seed-demo.sh` stops with "A demo server
failed to announce its address."

## Step 3: what W10-1 changed

`Engine::reopen` and `Engine::withdraw` (`crates/hboard-core/src/engine/machine.rs`)
now call `close_hold(store, record_id)` in the same transaction. This removes
the record's hold and writes a `release` event with result
`{"target","held":false}` (DN-38). Before W10-1, a reopened record stayed in
needs-you as a hold. The check's `phase = 'withdraw'` reloaded the reopened
hold's page and withdrew that same record. After W10-1 the reload lands on
"This item is no longer waiting." The check depends on the hold workflow, not
on the route, response shape, step order, or timing.

This is the intended behavior. DN-38 records it, and the daemon tests
`reopen_and_withdraw_clear_holds` and `reopen_and_withdraw_drop_the_hold_and_replay`
cover it. The right fix is in the check, owned by the UI agent. There is no
daemon finding for a Rust agent.

Proof in a scratch copy at `a7f8a3d`: the same check was given the withdraw
change below (withdraw the held Decline item instead of the reopened one) and
run against the `a7f8a3d` daemon. The withdraw phase passed in 5 of 5 runs.
Each run then failed later, in `file`, which is how failures 2 and 3 were
found:

| Scratch check | Daemon | Runs | Result |
| --- | --- | --- | --- |
| `15741b2` (before UI-10) + withdraw fix | `15741b2` | 3 | 3 pass (whole script) |
| `f7cd99d` + withdraw fix | `f7cd99d` | 3 | 3 fail, file, strict mode: `getByText('Item created.')` resolved to `created-status` and `board-record-default#rec-…` |
| `a7f8a3d` + withdraw fix | `a7f8a3d` | 5 | 5 fail, file, same strict-mode error |
| `f7cd99d` + withdraw and file fixes | `f7cd99d` | 3 | 3 fail, pairing and revocation, `getByRole('link', { name: 'Devices', exact: true })` |
| `f7cd99d` + all three fixes | `f7cd99d` | 3 | 3 pass (whole script) |
| `a7f8a3d` + all three fixes | `a7f8a3d` | 5 | 5 pass (whole script) |

## Step 4: the fix

`app/scripts/check-real-ui.ts`

- After Reopen, the check asserts what W10-1 guarantees. The reopened record
  has `hold_json: null` and a new `run_id`. Needs-you lists only the Decline
  item's hold.
- The withdraw phase still reloads the reopened item's page. It now waits for
  "This item is no longer waiting." and asserts that no `Withdraw item` button
  is present. It then opens the remaining hold (`inbox-hold:<decline record>`)
  and goes through the same steps as before: Withdraw item, Reason, Withdraw
  item, Confirm withdrawal, "Item withdrawn.". It asserts the record is
  `withdrawn` with `hold_json: null` and that `/v1/status` reports no holds.
  The poll phase still requires a `withdraw` event.
- The file phase waits on `created-status` and asserts its text is "Item
  created.". It no longer uses a page-wide `getByText` that also matches the
  highlighted Board row.

`app/scripts/check-pairing.ts`

- The paired device opens Settings, then Devices, the same path `check-web.ts`
  already uses. The rest is unchanged: the device label, `GET
  /v1/owner/devices` 200, CLI revoke, and the "device session has ended"
  sign-in page.

No timeout, fixture count, or seeded data changed. No scenario was skipped,
and no assertion was removed. The withdraw scenario now withdraws a record
that still has a hold. That is the only way to reach `Withdraw item` in the UI.

Before and after, on the same `a7f8a3d` daemon: the unmodified check fails in
5 of 5 runs (table above). The fixed check passes in 5 of 5 scratch runs and
3 of 3 runs from the branch. The new `hold_json: null` assertion after Reopen
pins the W10-1 behavior. The check fails there if a daemon ever leaves a
reopened item held again.

## Branch verification

Daemon `a7f8a3d`, app built from the branch:

- `bash app/scripts/seed-demo.sh --check-direct`, 3 runs, all exit 0.
  Every run printed: approvals, holds, Board cursors, `CLI pairing,
  device-cookie Board and Devices access, and CLI revocation passed.`,
  `Chrome 158.0.8127.107: real sign-in, inbox, approve, reject, release,
  reopen, withdraw, file and polling passed.`, plus both wildcard daemon lines.
- `bash app/scripts/seed-demo.sh --check` (through the dev proxy), 2 runs,
  both exit 0, with the same lines.
- `env -u FORCE_COLOR bash app/scripts/ui-verify.sh`: exit 0,
  `UI VERIFY OK 66 tests` (`5 passed, 0 failed` Contract, `40 pass` / `0 fail`
  Bun, plus 21 browser checks). That is the same count UI-10 and UI-11
  reported on main.

## Not covered

- `app/scripts/check-forms.ts:90` (`e2e-ui.sh forms`) also waits on a
  page-wide `getByText('Item created.', { exact: true })`. If that flow lands
  on the Board with `&item=`, it can hit the same strict-mode error. It was
  not run here. It is not part of `seed-demo.sh`.
- `check-web.ts` uses the stateless mock, whose filing reply (`r4`) is not a
  Board row, so its `getByText('Item created.')` matches one element. It
  passes inside `ui-verify.sh`.
