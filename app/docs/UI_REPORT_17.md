# UI-17 · Merge loop state with organization inheritance, restore the approval fingerprint

Branch `ui/merge-loop-org`. It starts from `origin/ui/loop-state` (`73a49c7`, UI-12) and merges `origin/ui/org-inheritance` (`7df1b3c`, UI-13) into it. `origin/main` was `a7f8a3d` at the start, which UI-13 already contains. During the work `main` moved to `2ed1ec4` (WO-31), and that was merged too, without conflicts. Neither branch's history was rewritten. This branch edits nothing under `crates/`. Every real check ran against a daemon built from this tree, so its `crates/` and `examples/` matched `origin/main` at the time of the run.

Commits:

- `Merge organization inheritance into loop-state UI`: conflict resolution only.
- `UI-17: restore the approval fingerprint and name credential patterns`: the fingerprint, the credential scan and its tests.
- `UI-17: report`, then `Merge origin/main (2ed1ec4, WO-31)`, then this report's final update.

## Conflicts

`git merge` reported the five files the order named. Each keeps both sides.

| File | UI-12 side (loop state, stuck sessions) | UI-13 side (memberships, inheritance) | Resolution |
| --- | --- | --- | --- |
| `app/scripts/check-agents.ts` | Opens Needs you and counts the stuck-sessions block; probes `/v1/needs-you` with a role token | Checks the many-projects roster; probes `/v1/agents/all` | Both blocks run in order. The role-token probe covers `/v1/settings`, `/v1/about`, `/v1/agents?project=default`, `/v1/needs-you` and `/v1/agents/all`, and each must return 403. |
| `app/scripts/mock-daemon.ts` | `/v1/needs-you` is owner-only; the identity's session count follows the loop fixture; the planner session is `loop-3` and carries loop state | `/v1/agents/all` is owner-only; `live_session_count` (selected project) differs from `total_live_sessions` (all projects); the planner row moves to the consuming project in shared worlds | All five routes are owner-only. `total_live_sessions` is the loop fixture's count (UI-12's number), and `live_session_count` is that count minus the session in the other project, so it keeps UI-13's per-project and total distinction (solo-day gives 2 and 3, the same values UI-13 used). The planner session keeps id `loop-3` and its loop state, under UI-13's project name. |
| `app/scripts/world.ts` | `fixtureRoles` returns role objects merged into the parsed example `roles.yaml` | `fixtureRoles` rewrote the example YAML text; adds the `web` inherits entry and the roles library copy | Both sides fixed the same bug (fixture roles replacing the example roles). UI-12's object merge is kept. UI-13's `inherits` entry and the roles-library copy are kept. |
| `app/ui/agents.ts` | Adds `presentLoop` | Adds the `all` roster and project filter parameters to `presentAgents` | Both functions as written. |
| `app/ui/app.test.contract` | "Needs you shows a stuck session" | "Projects shows the shared roles library" | Both tests. |

The merge left one defect that `git` did not flag: UI-12 gave `mockDaemon` a `world` parameter (used by `check-loop.ts`), and UI-13 declared `const world` from the `X-HBoard-Fixture-World` header. The merged file declared `world` twice, so every mock-backed check failed to load. The header value is now `fixtureWorld` and drives only UI-13's lines (shared projects, hostile kinds, the degraded 404). The parameter drives only UI-12's loop fixture. Each caller gets the same data it got on its own branch.

## Approval card

Before (UI-13): agent notes, the untrusted-input notice, the summary, then the "inherited by" impact text and the decision controls. The fingerprint line was gone.

After (this branch): agent notes, the untrusted-input notice, the summary, **`Summary fingerprint` followed by the first 12 characters of `summary_hash`** (monospace, muted, 12 px), then the "inherited by" impact text and the decision controls. The fingerprint line matches `origin/main` character for character. The decision POST still sends the full `summary_hash`. The binding and the other elements are unchanged.

## No-secret checks

No script check removed the fingerprint. UI-13's report says it was removed "to meet the no-hash requirement", a reading of the order text. The existing checks only compared literal values (`!html.includes(secret)`, `!body.includes(token)`). They are now one helper, `app/scripts/credential-scan.ts`, which names the forbidden values precisely:

- a role token by shape, `hb-<role>-<32 hex>`, the format `tokens.rs` issues, even when the check does not know the value;
- each named secret by value: the UI secret, the `hboard_ui` session token read from the browser context, and the probe's role token;
- the SHA-256 hex of each named secret, which is how the daemon stores tokens;
- the field names `token_hash`, `device_token_hash` and `session_token_hash`.

It does not flag a bare 64-character hex value, so summary, record and revision digests pass.

Where it runs:

- `check-agents.ts` (real daemon): the Agents page at 160 to 1280 px, each 403 response body, and the inbox page. It also opens the first real approval and waits for `Summary fingerprint <first 12 of summary_hash>`, scans it (pass), **plants the real role token from `hboard token create` into the DOM and requires the scan to fail with "The DOM contains an agent token"**, removes it, and scans again (pass). Output in solo-day: `Real approval fingerprint 384b016a5c24 passed; planted role token rejected.` The same line printed in hostile, degraded and many-projects.
- `check-accessibility.ts` (mock, through `check-web.ts` in `ui-verify.sh`): on the hostile approval at all four widths it waits for `Summary fingerprint fixture-hash` and scans; at 160 px it plants `hb-builder-0123456789abcdef0123456789abcdef` and requires the failure. Output: `Approval fingerprint passed; planted DOM agent token rejected.`
- `credential-scan.test.ts` (Bun unit): a full summary hash, record digest and fingerprint pass; a planted token fails without being named; a named session secret, its SHA-256 and a `token_hash` field each fail.

## Verification

`bash app/scripts/ui-verify.sh`: `UI VERIFY OK 77 tests` (Exact contract tests, 49 Bun unit tests, source and bundle checks, mock browser coverage). Each branch reported 70 on its own. The merged count includes the three new `credential-scan.test.ts` tests.

Real daemon checks, `bash app/scripts/e2e-ui.sh <scenario>`, daemon built from this tree (crates identical to `origin/main`). Passed, exit 0:

- `world`, `agents`, `settings` in solo-day, hostile, degraded and many-projects (12 runs);
- `layout <world> 0 agents --assert-width` in solo-day, hostile and degraded;
- `layout hostile <w> inbox --assert-width --mock-loop` (stuck sessions), `layout solo-day <w> approval --assert-width` (restored fingerprint), and `layout many-projects <w> {shared-approval, shared-document, settings-projects, agents} --assert-width`, each at 160, 320, 768 and 1280 px (24 runs);
- `loop`, `loop-real`, `lifecycle`, `sessions`, `hiddentab`, `retention`, `faults`, `decisions`, `speed`, `arrivals`, `nodes`, `corpus`, `aged`, `appearance`, `planning`, `planning org-sharing`;
- `bash app/scripts/probe-exact-network.sh`.

That is 56 of 59 runs in the first pass. The three that did not pass:

1. **`bash app/scripts/seed-demo.sh --check-direct`: known failure, handled by UI-18.** It times out after 7000 ms waiting for the **Withdraw item** button. Before that it passed sign-in, approval context and age, hold context and record steps, Board cursors, approve, reject, release and reopen. The file, poll, pairing and revocation phases and the wildcard peer-login check did not run, because the script stops at the first failure. Not fixed here, timeout unchanged.
2. **`forms`: pre-existing flake, not caused by this branch.** `getByText('Item created.')` sometimes matches two elements: the status line and the highlighted new row on the Board, when that row lands on the first page. Three runs on unchanged `origin/main` (`a7f8a3d`, same daemon) gave 1 pass and 2 failures. Three runs on this branch gave the same result. UI-10 last reported it passing. The check was not changed. It needs its own order.
3. **`live`: passed on rerun.** In the first pass, which ran in parallel with about 40 other browser checks, the browser page closed at tick 52 after 52 healthy ticks ("Target page, context or browser has been closed"). Run alone, it exited 0 after 240 ticks over 1204 s: no delay over 5 s (median 1797 ms), `caughtUp: true`, no cursor gaps or repeats across 1439 events, and no errors.

So 57 of 59 runs passed, counting the `live` rerun.

### Final pass, daemon at `2ed1ec4` (WO-31)

After merging `2ed1ec4`, I rebuilt the daemon and reran everything:

- `ui-verify.sh`: `UI VERIFY OK 77 tests`, including `Approval fingerprint passed; planted DOM agent token rejected.`
- The same 58 scenario runs as above, without `live`: 57 passed. `forms` passed this time, which is consistent with the flake. `agents` printed `Real approval fingerprint <12 hex> passed; planted role token rejected.` in all four worlds.
- `seed-demo.sh --check-direct` failed again at **Withdraw item** (known, UI-18), after the same phases passed.
- `live` alone: exit 0, 240 ticks over 1204 s, median delay 1805 ms, none over 5 s, `caughtUp: true`, no cursor gaps, no errors.

## Follow-up for a new UI order

WO-31 (DN-104, `docs/LOOP_UI_CONTRACT.md`) makes `stuck_sessions` JSON `null` when the daemon cannot read stuck sessions. The contract asks the UI to say that stuck sessions could not be loaded and not to treat `null` as `[]`. The app's inbox reader (`presentStuckSessions` in `app/ui/inbox.ts`) predates that rule and still treats any non-list as no stuck sessions. That is a new UI requirement, outside UI-17's scope, so this branch does not change it.

## Not done

The Withdraw item timeout, the `forms` flake and the WO-31 `null` display are out of scope. No check, timeout or fixture value was weakened.
