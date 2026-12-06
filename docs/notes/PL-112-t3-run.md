# PL-112 — Live T3 qualification, phase A (2026-12-06)

**Phase A rerun 2 stopped before pairing: 0/5 phase-A paid Cursor turns (0/6 overall). Live qualification remains pending.**

## Phase A rerun 2 at `ae0e0ce7`

| Step | Evidence / outcome |
|---|---|
| 1 — Build | Isolated `cargo build --locked -p hboard --bin hboard --bin hboard-runner` exited `0`. Both binaries reported `0.1.0 (ae0e0ce7, schema 21)`. CLI: `v0.1.14-nightly.20261205.5748`; source server pin: `0.1.14-nightly.20261205.5748`; MCP pin: `2025-06-18`. No fresh live MCP negotiation. |
| 2 — Setup | Temporary HOME prepared. No daemon, T3 project, or role started: the launch preflight below found a configuration blocker. |
| 3 — Project MCP | Not exercised. No global setting changed, and no conclusion about project-local token delivery can be drawn from this rerun. |
| 4 — Pair and drive | Not attempted. Cursor `gpt-6.2-sol` with `reasoning=low` was the exact authorized selection. The T3 runner `Target` rejects unknown fields and accepts only project ID, provider, model and a duration limit. Its launch payload sends provider and model only. The CLI exposes model options, but launching through it would bypass the runner being qualified. The effective reasoning setting on an optionless runner launch was not verified. |
| 5 — Idle and re-prompt | Not reached; no join, claim, submit, idle or re-prompt. |
| 6 — Limit and stop | Not reached; no live runner exit, thread state or interruption to report. |
| 7 — Handoff | Temporary evidence retained. No in-progress step, thread ID, or live process to hand off. |

Both `t3 auth session list --json` snapshots exited `0`: 12 sessions
before and after, with no added or removed session IDs. The pairing list
was empty before and after. No bearer was issued, so no auto-revocation
or same-bearer `401` was observed. No canary was injected or counted.
No T3 project or thread was created, so no soft deletion or purge was
needed. No restart, phase C, or test suite was run.

## Historical phase A rerun

DN-271 adds one-shot runner revocation and same-bearer `401` verification,
tested only against the fake server. After merge, the owner can rerun
phase A with the full budget (five phase-A turns plus one reserved turn).
Keep restart for a later slot with no active thread. SIGKILL cannot run
cleanup; use the manual cleanup documented for PL-113 if needed.

## Phase A rerun at `e8f0be21`

| Step | Evidence / outcome |
|---|---|
| 1 — Build | `cargo build --locked -p hboard --bin hboard --bin hboard-runner` succeeded with an isolated target directory. Both binaries reported `0.1.0 (e8f0be21, schema 21)`. CLI: `v0.1.14-nightly.20261205.5748`; canonical source pin: `0.1.14-nightly.20261205.5748`; MCP pin: `2025-06-18`. The live wire values were not re-measured. Planned Cursor: `gpt-6.2-sol`, reasoning `low`; not invoked. |
| 2 — Setup | Disposable directory and test HOME prepared. No live project, role, or daemon was instantiated after the preflight found the cleanup blocker. |
| 3 — Project MCP | PL-80 showed config loading, not delivery of a valid agent token. This rerun did not test project-local delivery and did not change global settings. |
| 4 — Pair and drive | Not attempted at this revision. The runner could exchange the pairing code and initialize MCP but had no bearer revocation or same-bearer `401` verification path. A CLI session revoke alone would not demonstrate the required same-bearer `401`. |
| 5 — Idle and re-prompt | Not reached; no join, claim, submit, idle, or re-prompt was observed. |
| 6 — Limit and stop | Not reached; no runner exit diagnostic, live interruption, or stop was observed. |

No pairing code, OAuth bearer, session or agent token was issued in this
rerun, so there is no revocation status or `401` to report. No canary was
injected or counted. No T3 project or thread was created or needed
deletion. Neither the test daemon nor runner was left running. No
workspace tests or full gate were run. Phases B and C were not attempted;
there is no in-flight step to carry across a restart.

## Original phase A attempt (`3f4bf646`)

Built only `hboard` and `hboard-runner` from `3f4bf64651213c2877ea71fb6bac3c4572cdb45b`
in a temporary target directory. Both report `0.1.0 (3f4bf646, schema 21)`.
The T3 CLI reports `v0.1.14-nightly.20261205.5748`. The runner pins that
exact string and MCP `2025-06-18`. The planned Cursor model was
`gpt-6.2-sol` (`reasoning=low` in PL-119c); no model was invoked.

On the real loopback T3 endpoint, a read-only preflight issued a five-minute
pairing code, registered an OAuth client (`201`), exchanged the pairing
decision (`200`) and authorization code (`200`), and initialized MCP (`200`).
The response negotiated `2025-06-18` and advertised `serverInfo.version` as
`0.1.14-nightly.20261205.5748` (no leading `v`). At this revision the runner
compares that field literally against the pin and would return `E-RUN-127`
before launching a thread. This is a source-derived diagnostic, not an
observed runner exit. The wire value is not independent binary provenance.
No adapter changes or alternate launch were attempted.

Neither test process was started; no T3 project or thread, HBoard role,
agent token, or live lease was created. Project-local MCP delivery,
join/claim/submit, idle and re-prompt, actual interruption, and all runner
limits remain unverified. No canary was injected or counted. No T3 restart,
post-restart recovery, or final cleanup took place during the run. The thread
exchanged the read-only pairing code and discarded the bearer without
revoking it. The operator later revoked the read-only session using the
session revocation command. No HTTP 401 was verified because the bearer
value was no longer available. Five inert OAuth client registrations remain
on the owner's T3 server; their bearers have been revoked. No global settings
or existing threads were changed during the run.
