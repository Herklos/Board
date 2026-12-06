# Browser harness triage

Base: `8fa61a6`. Rebuilt the browser bundle before the baseline. The first
four launches failed before starting a daemon: `AssertionError: Build hboard
or set HBOARD_BIN before running the checks`. Wall times in launch order
(`loop-real`, `decisions`, repeated): 0.130, 0.141, 0.122, 0.128 s. Built the
local binary and repeated observation without source changes.

| Check | Stage | Result and exact failure | Wall seconds | Frequency / cause / action |
|---|---|---|---|---|
| `loop-real` | Baseline | Exit 1 twice: `Fixture request /v1/call/pass_up returned 200 domain_grant_denied` | 1.221, 0.836 | Constant. Fixture role grant present; item domain grant absent. |
| `decisions` | Baseline | Exit 1 twice: `Fixture request /v1/call/pass_up returned 200 domain_grant_denied` | 0.828, 0.548 | Constant. Same fixture grant omission. |
| `loop-real` | Grant only | Exit 1: `waitFor: Timeout 30000ms exceeded` waiting for exact evidence in `stuck-sessions` | 35.437 | Observed once. Harness looked in the list; evidence is in the selected detail. Open the card and retain all detail assertions. |
| `decisions` | Grant only | Exit 1: `The desktop inbox must match daemon rows and their order`; three extra `inbox-question:` rows in actual | 8.648 | Observed once. Harness omitted daemon questions from the expected ordered list. Include them in the comparison. |
| `loop-real` | Both harness fixes | Exit 0: evidence, focus, overflow and record navigation passed at all four widths | 3.305; 2.068, 1.996, 2.189 | Green on all three traced repeats. |
| `decisions` | Both harness fixes | Exit 0 initially; repeat exits 0, 1, 1. Exact failure: `P0: accepted a stale decision while replacement text was still absent` | 4.834; 2.410, 2.195, 2.013 | Intermittent hit in the live summary replacement scenario. No product change or suppression. |
| `decisions` | Request hash diagnostic | Exits 0, 1, 0. The failed run sent the replacement hash, received 200, and replacement text was not visible after response | 2.547, 2.657, 2.875 | The captured failure is not daemon acceptance of an old hash. Whether replacement text was visible at click time remains unverified. |

## DN-355 — Question fixture authorization and inbox assertions

Both worlds enable `HBOARD_EXPERIMENTAL=1` in the daemon environment.
`ask` succeeded before the fix; `pass_up` was rejected at the item domain
boundary despite the role's `coordinate` grant. The harness now extends only
the default domain in the disposable question project. No role grants were
changed. `answer_question` is enabled but neither check invokes it; its
runtime authorization was not verified. The UI checks still assert exact
evidence, keyboard navigation, and equality of the full ordered inbox.

## DN-356 — Live summary replacement follow-up

Historical observation; DN-357 below resolves the classification for the
failures reproduced with click-time tracing.

Reproduce with `bash app/scripts/e2e-ui.sh decisions` on the fixed harness.
The relevant sequence is to open a pending approval in a paired browser,
update only its `summary` and `summary_hash` in the disposable database, then
activate Approve in the open detail. Expected for a click on the original
summary: `POST /v1/approvals/{id}/decide` returns `409 summary_changed`, the
replacement appears, the approval stays pending, and there is no retry.
Observed intermittently: 200. One captured request carried the replacement
hash and the text was absent **after** the response. This is a suspected UI
decision/display race, not a confirmed stale-hash bypass: post-response
visibility cannot establish what was on screen at activation. The direct
old-hash control returned 409. The test continues to fail on 200.

## Replay and isolation

```sh
cargo build --locked -p hboard --bin hboard
bash app/scripts/build.sh
for check in loop-real decisions; do
  for run in 1 2 3; do
    HBOARD_E2E_TRACE=1 bash app/scripts/e2e-ui.sh "$check"
  done
done
```

Use Bun 1.4.2 on `PATH`. The fixture binds port `0`, uses a disposable
HOME/project, and Playwright launches Chrome with a disposable profile.
Observed HTTP methods: GET and POST in fixture and browser traffic.
Trace output omits URLs, credentials and request bodies.

| Check | Traced ports | Daemon PIDs | Chrome PIDs |
|---|---|---|---|
| `loop-real` | 55296, 55404, 55528 | 97162, 97498, 97718 | 97241, 97535, 97745 |
| `decisions` | 55354, 55465, 55581 | 97390, 97616, 97779 | 97402, 97646, 97790 |
| `decisions` diagnostic | 55662, 55756, 55822 | 98282, 98509, 98634 | 98293, 98525, 98645 |

Earlier untraced port and PID values were not recorded. All traced PIDs
were absent after completion. The harness enforced daemon exit and removed
normal fixtures; the three intentionally retained failure fixtures were
removed after diagnosis.

## DN-357 — Classify and isolate the stale approval scenario

The opt-in capture-phase click listener reads the rendered detail before
the application handles Approve. It classifies both summary texts and the
12-character fingerprint the UI renders, then independently compares the
full POST hash against both fixture hashes. It logs labels and status only.

| Stage (`decisions`) | Green | (a) New text and matching hash at click, HTTP 200 | (b) New hash without new text at click | (c) Other |
|---|---:|---:|---:|---|
| Before refresh gating | 7/10 | 3/10 (runs 5, 7, 10) | 0/10 | 0/10 |
| Initial refresh gate | 8/10 | 0/10 | 0/10 | 2/10: `continue: Route is already handled!` when unregistering an active route |
| Refresh gate with handler drain | 10/10 | 0/10 | 0/10 | 0/10 |
| Final harness, trace unset | 1/1 | Not instrumented | Not instrumented | 0/1 |

The three reproduced HTTP 200 failures were a harness race: a live inbox
read replaced the displayed text and fingerprint before activation. The
original text was absent and the POST carried the replacement hash each
time. No decision on unseen replacement text was observed. The earlier
post-response measurement was not evidence of what was displayed at click.

The stale phase now waits for the original text, defers only the clicking
page's inbox reads, mutates SQLite, and clicks the still-stale detail.
The POST goes unmodified to the daemon. Once its response arrives, the
harness releases those reads and drains the handler before removing it.
All ten final runs displayed the original text and fingerprint at click,
sent the original hash, received 409, rendered the replacement, and left
the approval pending without resubmitting. The direct old-hash control
and all existing assertions remain. No product code or fixed wait changed.

Replay: `for run in {1..10}; do HBOARD_E2E_TRACE=1 bash app/scripts/e2e-ui.sh decisions; done`.
Observed GET and POST. The three retained red fixtures were removed, and
none of the PIDs from the three ten-run batches remained after completion.

| Batch | Ephemeral ports | Daemon PIDs | Chrome PIDs |
|---|---|---|---|
| Before gating | 56653, 56702, 56764, 56823, 56876, 56922, 56975, 57033, 57080, 57129 | 4475, 4574, 4718, 4907, 5044, 5119, 5279, 5463, 5655, 5973 | 4486, 4585, 4732, 4918, 5055, 5130, 5311, 5484, 5692, 5984 |
| Initial gate | 57222, 57285, 57342, 57408, 57496, 58240, 58307, 58385, 58438, 58507 | 7720, 8144, 8686, 9298, 9584, 10550, 10731, 10859, 10982, 11118 | 7825, 8265, 8809, 9397, 9608, 10561, 10762, 10879, 10993, 11133 |
| Final gate | 58658, 59546, 59802, 59877, 61023, 61203, 61506, 61580, 61658, 61750 | 13584, 14825, 15297, 15437, 15577, 15889, 16296, 16740, 16912, 17209 | 13652, 14919, 15311, 15449, 15588, 15948, 16417, 16753, 16925, 17307 |
| Additional traced smoke | 61839 | 19584 | 19609 |

## Live replacement before approval (DN-362–DN-364)

- **DN-362 — Ordering.** `decisions-live` opens a pending approval and waits
  for its original summary and fingerprint. It replaces one row in the
  disposable SQLite database, then creates a fixture record to advance the
  event cursor (the SQL edit does not emit an event). The open page refreshes
  via normal event polling. The check waits for both replacement fields to
  become visible before clicking Approve, with no reload or fixed sleep.
- **DN-363 — Red first.** A temporary Playwright route for the decision POST
  recorded and forwarded the original `summary_hash` via `route.continue`
  with an overridden JSON body. The daemon returned `409 summary_changed`
  and the replacement-hash assertion failed. The route was removed and
  replaced with passive request observation; no product code changed.
- **DN-364 — Green.** All five runs sent the full replacement hash, received
  200 for the intended approval, and checked one POST, one matching decision
  event, and absence from the pending approvals API. The existing scenarios
  passed unchanged. Tracing observed GET and POST in the browser and fixture.

| Check | Result | Seconds | Port | Daemon PID | Chrome PID |
|---|---|---:|---:|---:|---:|
| Live, initial fixture without event | Timed out waiting for replacement | 13.490 | 59093 | 93375 | 93444 |
| Live, old-hash mutation | Expected failure (409) | 4.983 | 59405 | 95121 | 95170 |
| Live 1 | Pass | 5.089 | 59518 | 95792 | 95870 |
| Live 2 | Pass | 4.549 | 59563 | 95974 | 95991 |
| Live 3 | Pass | 4.665 | 59609 | 96227 | 96261 |
| Live 4 | Pass | 4.521 | 59663 | 96429 | 96460 |
| Live 5 | Pass | 5.036 | 59723 | 96687 | 96762 |
| `decisions` | Pass | 3.008 | 59810 | 97050 | 97071 |
| `loop-real` | Pass | 2.687 | 59874 | 97200 | 97247 |

Replay from the worktree with Bun 1.4.2 on `PATH`:

```sh
cargo build -p hboard
bash app/scripts/build.sh
export HBOARD_E2E_TRACE=1
for run in 1 2 3 4 5; do bash app/scripts/e2e-ui.sh decisions-live || exit; done
bash app/scripts/e2e-ui.sh decisions
bash app/scripts/e2e-ui.sh loop-real
```
