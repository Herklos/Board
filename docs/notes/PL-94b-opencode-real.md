# PL-94b — Live OpenCode qualification

HBoard and HBoard runner `0.1.0` (`c451737d`, schema 21), OpenCode
`1.19.6`, model `grok-4.3`. A real runner drove one opt-in builder role
against a disposable loopback daemon. Only the counting proxy received
the provider credential. OpenCode used a placeholder and a loopback
provider endpoint.

| Question | Result |
|---|---|
| Did HBoard accept a submission with passing test evidence? | **Yes, advanced to review.** OpenCode joined and claimed the disposable builder step, then `hboard_submit` returned `state: verifying` with the operator-run local proof `/usr/bin/true`, exit `0`. The runner later logged `ended done`. Review and landing were out of scope. |
| Did a roughly 25-second active-turn deadline stop the turn (`E-RUN-139`)? | **Yes locally; no OpenCode abort acknowledgement.** At `max_seconds: 25`, both trials logged `OpenCode guard abort unconfirmed` and `E-RUN-139` 27 seconds after `started`. The fallback closed the runner-owned child. The first step was still `queued` at the deadline; the controlled slow trial kept its acquired lease, owner and attempt `0`. |
| Did `daily_tokens` interrupt an active turn (`E-RUN-140`), block a new one, and persist across restart? | **Yes.** Cap `100`, observed ledger total `1984`. `E-RUN-140` occurred two seconds after `started`, while the step was `queued`. There were no new reservations before restart or during the ten-second observation with the replacement runner alive, two eligible offers, and the same usage ledger. The log explicitly recorded `E-RUN-140 OpenCode daily token limit blocks start`. |
| Did killing a verified runner-owned server with an active lease trigger relaunch and reconciliation without a second agent? | **Yes for relaunch and reattachment without replay.** After verifying parent and disposable cwd, sent `SIGKILL` to the OpenCode child while its step was `leased`, attempt `0`. A new child under the same runner connected about a second later in the same cwd. The lease owner and attempt were unchanged; one builder identity and five HBoard sessions before and after the kill. The OpenCode profile kept one session, one user message and an incomplete assistant turn. The proxy remained at 23 counted slots across the kill and reattachment. This did not show work automatically continuing after the crash. |

On the initial attempt, `hboard_claim_next` sent `record_id: "*"` and
returned `step_id: null`; later joins omitted both `model` and
`model_family` and returned `unknown_model`. The runner still logged
`ended done`. That label is not evidence of board acceptance. The role
also persisted its retry timestamp even when the configured cooldown
changed.

The unpaid loopback preflight verified `grok-4.3` and the fixture-specific
outbound tool schema: require the model and family on join, and omit the
optional record filter on claim. The proxy also supplied fixture
instructions; it did not substitute tool results or make HBoard calls.
The paid retry then joined and claimed via the actual tools. Its first
submit returned `tests_not_passing` because the default role check
required `cargo test`. The next disposable fixture configured
`/usr/bin/true` as the role's check, used a fresh runner profile, and
submitted the result of the operator's actual local execution.

The controlled deadline trial selected the fixture's join, claim and
heartbeat tool sequence in the outbound request. OpenCode executed its
own HBoard calls. After it acquired the lease, the proxy held the next
already-settled provider response for 40 seconds. This isolates an active
turn waiting on a slow response without requiring an unbounded upstream
call or granting shell access. The first deadline trial saw zero
upstream reservations in the following 60.01 seconds. The controlled
trial measured **zero local proxy requests and zero upstream
reservations** in 60.00 seconds after the guard entry; its lease was
unchanged at the end of the observation. The provider had already
settled the held response, so neither trial proves provider-side
cancellation of an in-flight generation.

## Spend and shutdown

The proxy serialized requests, bounded output at 256 tokens, reserved
estimated cost before sending, and was configured for a local `429`
at the request or spend fence (40 requests, $4 cumulative, $1 per
request). This was a trial guard, not a provider-console billing limit.
No live threshold was deliberately crossed. Nine requests initially
settled with HTTP 200. A tenth reservation did not settle before shutdown,
so its forwarding, usage and bill are unconfirmed. The continuation used
a new proxy seeded with all ten slots and $0.05455315, including that
reservation at its full estimate. It did not retry request 10 or reset
the budget. All 16 continuation requests settled with HTTP 200.

Input includes cached tokens. Currency columns use nanodollars. The
cumulative column includes the full estimate for slot 10.

| Call | Input | Cached | Output | Cost | Run cumulative | Pre-send reservation |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 3282 | 128 | 116 | 4258100 | 4258100 | 46852500 |
| 2 | 3526 | 128 | 30 | 4348100 | 8606200 | 49585000 |
| 3 | 3570 | 3456 | 4 | 843700 | 9449900 | 50515000 |
| 4 | 3316 | 128 | 25 | 4073100 | 13523000 | 47272500 |
| 5 | 3386 | 128 | 25 | 4160600 | 17683600 | 48612500 |
| 6 | 3456 | 3328 | 25 | 888100 | 18571700 | 49952500 |
| 7 | 3526 | 3456 | 7 | 796200 | 19367900 | 51292500 |
| 8 | 1799 | 128 | 68 | 2284350 | 21652250 | 28310000 |
| 9 | 1954 | 1792 | 39 | 658400 | 22310650 | 30735000 |
| 10 | — | — | — | unknown | 54553150 | 32242500 |
| 11 | 1973 | 128 | 42 | 2436850 | 56990000 | 30165000 |
| 12 | 2138 | 1920 | 20 | 706500 | 57696500 | 32290000 |
| 13 | 2241 | 2048 | 150 | 1025850 | 58722350 | 33600000 |
| 14 | 2473 | 2176 | 168 | 1226450 | 59948800 | 36482500 |
| 15 | 1973 | 128 | 42 | 2436850 | 62385650 | 30165000 |
| 16 | 2144 | 128 | 26 | 2610600 | 64996250 | 32290000 |
| 17 | 2250 | 2048 | 61 | 814600 | 65810850 | 33600000 |
| 18 | 2368 | 2176 | 11 | 702700 | 66513550 | 35200000 |
| 19 | 1942 | 128 | 42 | 2398100 | 68911650 | 29787500 |
| 20 | 1942 | 1920 | 42 | 516500 | 69428150 | 29787500 |
| 21 | 1942 | 1920 | 42 | 516500 | 69944650 | 29787500 |
| 22 | 2108 | 1920 | 21 | 671500 | 70616150 | 31912500 |
| 23 | 2215 | 128 | 37 | 2726850 | 73343000 | 33222500 |
| 24 | 1957 | 128 | 42 | 2416850 | 75759850 | 29915000 |
| 25 | 2125 | 1408 | 22 | 1232850 | 76992700 | 32055000 |
| 26 | 2226 | 128 | 35 | 2735600 | 79728300 | 33362500 |

PL-94b used **26 of 40 slots**. Settled spend: **$0.04748580**, or
**$0.07972830** including the unsettled reservation at its full estimate.
Including the prior **$0.06653195**, settled spend is **$0.11401775**, or
**$0.14626025** with that estimate included. The reservation is not a
measured charge.

Count-only credential scan: worktree **0**, private trial tree **0**,
OpenCode logs **0**. The isolated processes exited and both trial proxy
copies were removed. The original credential file remained operator-owned.
No workspace tests, packaging, service operations, or production
daemon were used.
