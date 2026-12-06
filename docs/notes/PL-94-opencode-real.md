# PL-94 — OpenCode through the real runner

Partial result, 2026-12-06. HBoard and HBoard runner `0.1.0` from
`93d639aa`, schema 21; OpenCode `1.19.6`; model `grok-4.3`.
One disposable project and one opt-in builder mapping ran under a
private home with an ephemeral loopback daemon. Only the counting proxy
received `BOARD_XAI_API_KEY`; OpenCode used `placeholder` via
`PL94_PLACEHOLDER_KEY` and the loopback proxy. This does not test native
xAI credential injection into the runner.

| Check | Result and evidence |
|---|---|
| Real runner, join and claim | **Yes.** OpenCode recorded `hboard_join: completed` and `hboard_claim_next: completed`; the board showed `builder / implementation / leased`, attempt `0`, with a lease owner. |
| Submit and finish | **No.** `hboard_submit` was invoked and returned `tests_not_passing`. The default coding workflow requires passing test evidence; the synthetic submission did not meet it. The runner logged `ended done` after OpenCode finished its turn, but the board step remained leased. |
| Idle re-prompt | **Yes.** One OpenCode session contained two user messages and the runner logged `ended done` followed by `started` while work was still eligible. This was before a successful claim. |
| Marker stop | **Yes.** `hboard runner stop` produced `default/builder stop requested` during an active run; the runner exited. |
| Duration stop | **Yes for idle server lifetime only.** At `HBOARD_OPENCODE_IDLE_SECONDS=5` the runner logged `OpenCode server idle stop`, and the child exited. **No** active-turn deadline was demonstrated: the adapter's HTTP timeout and idle-server timeout are not an active-turn duration cap. |
| Crash during a leased step and recovery | **No.** A verified runner child was killed after checking its parent and disposable cwd; the step was still `queued`, attempt `0`, with no lease. A later fresh profile claimed work. An earlier restart logged `E-RUN-107 session lost after restart`; neither observation proves recovery of a leased step or replay behavior after its server dies. |
| Daily starts | **Yes.** At eight starts, the journal stayed at eight while the step remained `queued`, attempt `0`; the runner stayed up and the proxy received no new request. Raising the test cap allowed another start. Starts and upstream requests are separate counters. |
| Consecutive failures | **Yes in a focused runner unit test; no live demonstration.** `failure_cooldown_and_breaker ... ok` (1 passed) verifies the cooldown and blocks a further start after two consecutive failures even across a UTC day boundary. Live MCP rejections did not produce adapter failures: the runner logged `ended done` when the turn went idle. |
| Request and output caps | **Yes, local mock.** `200 × 30, 429`, exactly 30 forwarded. The mock saw `max_tokens: 256` for an input limit of 100,000. |
| Per-call cost cutoff | **Yes, local mock settlement.** Synthetic usage over $1 produced `200, 429`; only the first request reached the mock upstream. The live proxy also checks the estimate before sending, but the pre-send per-call rejection was not separately exercised. |
| Cumulative reservation | **Yes, local mock.** At 11,999,999,999 nanodollars, the next request returned `429`; none reached the mock upstream. |
| Credential matches | **Zero.** Count-only fixed-string scan: worktree `0`, private test tree `0`, OpenCode logs `0`. |

Join first failed with `unknown_domain`, then `role_mismatch` when the
model omitted the role, then `unknown_model` when it omitted the model
family. A disposable OpenCode instruction file supplied the exact role,
team, domain and model family; the adapter was scoped to `code`.
An early detached attempt lost its local proxy and did not generate paid
traffic. Subsequent paid batches used a managed loopback proxy and
recorded the counter before starting.

The proxy serialized attempts, capped output, journaled reservation and
settlement, and failed closed on unknown usage. It fenced the live run
at 30 forwarded attempts, $1 per call and $12 cumulative including
PL-89. The reservation is a conservative estimate based on request size
and output allowance, not a provider-console billing limit. No dollar
limit was deliberately exceeded against the paid upstream. PL-133
remains the prerequisite for unattended paid OpenCode use without this
isolated test guard.

## Paid ledger

All 29 upstream responses were HTTP 200. Input includes cached tokens.
Costs and cumulative totals below are in nanodollars; the cumulative
column starts at 14,102,950 nanodollars from PL-89. PL-94 spent
**$0.05242900**; PL-89 plus PL-94 spent **$0.06653195**.
One upstream request remained, insufficient for another join, claim,
and submit tool loop. No further paid batch was started.

| Call | Input | Cached | Output | Cost (nUSD) | Cumulative (nUSD) |
|---:|---:|---:|---:|---:|---:|
| 1 | 3189 | 128 | 108 | 4121850 | 18224800 |
| 2 | 3342 | 3072 | 27 | 1019400 | 19244200 |
| 3 | 3415 | 3328 | 116 | 1064350 | 20308550 |
| 4 | 3579 | 3328 | 27 | 1046850 | 21355400 |
| 5 | 3652 | 3456 | 115 | 1223700 | 22579100 |
| 6 | 3815 | 3584 | 27 | 1073050 | 23652150 |
| 7 | 3888 | 3712 | 115 | 1249900 | 24902050 |
| 8 | 4051 | 3840 | 7 | 1049250 | 25951300 |
| 9 | 4078 | 3968 | 107 | 1198600 | 27149900 |
| 10 | 4230 | 128 | 27 | 5220600 | 32370500 |
| 11 | 4303 | 4224 | 113 | 1226050 | 33596550 |
| 12 | 4464 | 4224 | 27 | 1212300 | 34808850 |
| 13 | 4537 | 4352 | 114 | 1386650 | 36195500 |
| 14 | 4699 | 4480 | 7 | 1187250 | 37382750 |
| 15 | 3317 | 128 | 29 | 4084350 | 41467100 |
| 16 | 3388 | 1920 | 27 | 2286500 | 43753600 |
| 17 | 3459 | 3328 | 2 | 834350 | 44587950 |
| 18 | 3481 | 3456 | 27 | 789950 | 45377900 |
| 19 | 3552 | 3456 | 2 | 816200 | 46194100 |
| 20 | 3357 | 1920 | 25 | 2242750 | 48436850 |
| 21 | 3427 | 2048 | 25 | 2195850 | 50632700 |
| 22 | 3497 | 3328 | 25 | 939350 | 51572050 |
| 23 | 3567 | 3456 | 7 | 847450 | 52419500 |
| 24 | 3383 | 2048 | 27 | 2145850 | 54565350 |
| 25 | 3453 | 128 | 25 | 4244350 | 58809700 |
| 26 | 3523 | 3328 | 70 | 1084350 | 59894050 |
| 27 | 3720 | 128 | 24 | 4575600 | 64469650 |
| 28 | 3827 | 3712 | 49 | 1008650 | 65478300 |
| 29 | 3955 | 3712 | 3 | 1053650 | 66531950 |

The isolated processes were stopped. No workspace tests, packaging,
system service operations, or production daemon were used.
