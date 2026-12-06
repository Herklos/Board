## Phases B and C — restart and duration limit (2026-12-06)

Base `50db8ce`, T3 `0.1.14-nightly.20261205.5748`, schema 21. The restart was
run by the operator outside any T3 thread, once, after the owner's written
confirmation that the other project loop was paused. Cursor `gpt-6.2-sol`.

**Preconditions.** No T3 thread active in either known project (host CLI
counts), no cursor SDK worker or CLI thread process, pairing list empty, the
rerun 8 daemon and runner stopped. A before snapshot recorded the build, time,
thread status counts, session IDs, pairing list and SHA-256 prefixes of four
settings files (hashes only, no content).

**Phase B — restart.** Method: graceful application quit (`osascript`
quit request), then relaunch with `open -a`; no settings write, no launchd
command. Quit requested 21:34:04, application gone 21:34:12 (Paris), relaunch
21:34:12, the T3 port listening again 21:34:13, CLI answering by about
21:34:25: roughly nine seconds of server downtime. After: same build string,
all four settings hashes identical, thread counts identical and none active,
pairing list empty. Session IDs: the desktop application's own session was
replaced by a new one; the eight other sessions were unchanged. This
verifies that a restart with no active thread leaves stored threads, sessions
and settings intact. Restart with an active thread was not tested.

**Phase B — leased fixture.** The retained rerun 8 database was copied and a
test daemon was started on the copy after the restart. The leased step
(lease not yet expired) was moved to `needs_check` by the sweeper on
daemon start (`moved_to_needs_check: 1`). A new builder session's
`claim_next`, with or without the record ID, returned `step_id: null`. A
leased step is therefore not resumable by claim after a daemon restart; it
surfaces for the owner. This is a daemon-restart effect observed after, not
caused by, the T3 restart. No MCP entry and no paid turn were used.

**Phase C — MCP entry and the duration limit.** A new disposable project, the
third public client from rerun 8 (no new client; total remains three), one
four-scope five-minute pairing for the add and another for the remove, each
with its own bearer. Add: entry acknowledged and read back, revoke `200`,
same bearer `401`, no session delta. The runner (`oauth_client_id_env` set to
the same client, `max_seconds: 20`, `daily_starts: 1`) paired with an ordinary
approval-required code; this time the runner accepted that client, since it
was registered with the runner's callback.

Turn 5 (paid turn five of six; usage not exposed) started 21:37:00 for a
fixture step instructing a long shell sleep. Independent host reads every four
seconds showed `running` until 21:37:13 and `interrupted` from 21:37:17.8
(approval-required mode throughout). The runner journal recorded `started`
and, 20 seconds later, `E-RUN-137`. HBoard calls seen by the daemon:
`join` 21:37:09, `claim_next` :11, `list_items` :14, `join` :17. The step
ended `queued` with no lease owner. The sleep command was never observed
to run, so whether the model stopped is unverified; `interrupted` is the host
state after the runner's single interrupt request. At +1 minute and +3
minutes the host still showed one thread, `interrupted` (its update time moved
once, to 21:39:17, without a status change). No second thread started: the
one-start cap held. Stopping the runner printed the OAuth revocation
confirmation (revoke and same-bearer `401`).

Remove: fresh four-scope pairing and bearer, entry removed (readback shows no
entry), revoke `200`, same bearer `401`, no session delta. The disposable
project was deleted with its thread. Final state: pairing list empty,
session IDs equal to the post-restart set, settings hashes equal to the
start, no daemon or runner left. No canary was injected, so no log scan
applies.

## Phase A rerun 8 — supervised delivery and client reuse

Base `93d639aa`, schema 21, T3 `0.1.14-nightly.20261205.5748`. Both
binaries built successfully. No workspace tests, T3 restart, global
settings changes, or production daemon use.

- **Existing client refused.** The real `hboard runner run`, configured
  with `oauth_client_id_env` pointing to the existing writer client, used
  an approval-required pairing code and an independently checked empty
  queue (`scratch/builder: 0`). It exited 1 with `E-RUN-138`. No thread or
  paid turn started, and no new client was registered by the runner. The
  unused code was revoked and session IDs were unchanged.
- **Fallback and add.** One new public client, registered with the runner
  callback, served both the writer and the runner:
  `eyJ2IjoxLCJuIjoiSEJvYXJkIFBMLTExMiBBOCIsInIiOlsiaHR0cDovLzEyNy4wLjAuMTozNzczL29hdXRoL2NhbGxiYWNrIl19.dtBqzmVvhdgDGpBixqrI7W7_JHcuQ0PAaXP0WrKin3g`.
  This brought the recorded residual client count to three. The project
  entry passed the owner-only env file path to `hboard mcp --env-file`.
  The fresh four-scope writer session
  `bffe6922-736d-4380-8172-95facd447052` added the entry and read it back;
  revocation returned `200`, the same bearer returned `401`, and the
  post-revocation session IDs matched the baseline.
- **Turn 1.** Thread
  `mcp:launch:ddc1afc371d61044de11aa1cdbcdb2802db5cf21024785c6e887181640bde2c8`
  started at 18:34:13 UTC in T3 `approval-required` mode. The board
  confirmed join, claim at 18:34:37 and HBoard approval
  `appr-e7421de4ae341057` pending at 18:34:40; nobody approved it. This
  was a board approval, not a pending T3 runtime request. T3 showed
  `completed` at 18:34:43, with no active run. Cursor reported `add_fact`,
  `claim_next`, `heartbeat`, `join`, `list_items`, `mcp_auth`,
  `propose_document`, `read_item`, `record_learning`, `report_papercut`,
  `request_approval`, `submit`, and `verify`; `ask` was granted but
  reportedly not visible. The board independently confirmed calls to
  `join`, `claim_next`, and `request_approval`. No usage figures were
  exposed by the board or the CLI thread read. The guard before the
  second offer was one observed start against a two-start runner cap.
- **Turn 2 and re-offer.** A second fixture made the same builder queue
  claimable again; the first fixture remained pending approval. After
  cooldown the same runner connection started
  `mcp:launch:e40a6a8c572f51107d29c4be8c1385727630027409ca92e219e74f7f7efd19fd`
  at 18:36:43 UTC. The host CLI independently observed a new thread ID
  with an active run in `approval-required` mode. This verifies
  re-offer of the role queue on a new thread, not reassignment of the
  first leased item. Two Cursor turns started here, four of six overall.
  The board recorded claim at 18:37:02, heartbeat at 18:37:08, and
  pending handoff approval `appr-ddb15971577c57ee` at 18:37:19. The
  stored step was `awaiting_approval`, not `leased` after the request.
  T3 independently reported `completed` at 18:37:22 with zero runtime
  approvals and no active run. The runner journal recorded `ended done`
  for both turns, after 30 and 39 seconds. Neither reached the
  45-second bound; no interruption or `E-RUN-137` was observed.
  Independent late reads at 18:36:26 and 18:38:30 respectively still
  showed both turns completed, with no active run or pending request.
- **Runner cleanup and handoff.** Runner session
  `67b6b5bf-1582-4bb0-9cde-353dcc3f1b65` was the only added session ID.
  Shutdown printed `T3 OAuth revocation confirmed`, which requires a
  successful revoke and same-bearer `401`. Session IDs returned to
  baseline. The local fixture client then left `step-9e03f230413bcd26`
  `leased` and unsubmitted. Its database and handoff note were retained
  outside the repository. No third turn was used.
- **Remove.** A separate fresh four-scope pairing and bearer issued
  writer session `8029427d-c4e0-473f-babf-9397cdd0d0ae`. Removal was
  acknowledged, one readback had zero entry matches, revoke returned
  `200`, the same bearer returned `401`, and session IDs matched the
  pre-operation reference. The count-only log scan found zero matching
  test-token lines. The env file was removed.
- **Final inventory.** The host CLI acknowledged soft-deleting the
  disposable project and its threads. The test daemon and runner
  exited; the retained database still showed the handoff step leased.
  No PL-112 pairing code or run-created session remained. The final
  session set had no new IDs and differed from the initial set by one
  absent unrelated `t3 thread cli` session
  (`6b410f32-b203-4354-aa28-282e6574611f`). Three inert public clients
  remain across reruns; no deregistration was attempted. Cursor token
  counts and cost were not observable.

## Phase A rerun 7, continuation 2 — live delivery and cleanup

Two disposable projects were created across rerun 7, never live at the
same time. The host CLI acknowledged both soft deletions. The second
project used a test-only daemon on an ephemeral loopback port and an
owner-only environment file. No T3 restart or global override.

| Step | Evidence |
|---|---|
| 1–2 | Reused `3bd787b7` binaries. Isolated daemon validation passed. Queue preflight found one claimable builder step after switching to a runner-scoped queue token and including the `code` domain. |
| 3 | Project MCP add and one readback succeeded. Writer session `a84be5d4-2651-449a-8169-51f7961f282f`: 12 → 13 → 12 sessions, revoke `200`, same bearer `401`. |
| 4 | One supervised Cursor turn. The fixture store confirms join, claim and submit: `step-ebcea3e47f8481e4` became `accepted`, followed by the human gate. The submitted report lists `join`, `claim_next`, `heartbeat`, `request_approval`, `record_learning`, `report_papercut`, `read_item`, `list_items`, `add_fact`, `submit`, `verify`, and `propose_document`. It also reports `mcp_auth`; `ask` was granted but not visible in discovery. |
| 5–6 | Re-offer was not exercised. The one-start guard prevented automatic additional launches. After 45 seconds the runner journal recorded `E-RUN-137` against the live launch. Independent T3 state and the thread ID were not captured; the code alone does not establish that T3 stopped. |
| 7 | The runner printed `T3 OAuth revocation confirmed`, emitted only after successful revocation and same-bearer `401`. Its public client ID was not captured before revocation. |
| 8 | Local fixture client left `step-7d67f71c18a8a18b` `leased`; this is a handoff fixture, not evidence of re-offer. Runner and daemon stopped. |
| 9 | Reused the writer client with a new pairing and bearer. Removal readback found zero entry matches. Writer session `9c97f3dc-9063-4ce8-b467-d896cd40f3a3`: 12 → 13 → 12 sessions, revoke `200`, same bearer `401`. Deleted the environment file and soft-deleted the project and its threads. |

Both entry readbacks and the count-only T3 log scan found zero test-token
matches. Final session IDs matched the second continuation's 12-session
baseline exactly; no active pairing codes. Two public client registrations
were made: the runner's and writer
`eyJ2IjoxLCJuIjoiaGJvYXJkLXBsMTEyLXdyaXRlciIsInIiOlsiaHR0cDovLzEyNy4wLjAuMTo2NTQzMi9jYWxsYmFjayJdfQ.kwRhhKHR922eGFItPuGb0LN22U9xJ6xCO0bGVIHdw8s`.
No client deletion was attempted. Cursor turns: 1/4 here, 2/6 overall.
Usage not observable; the runner was stopped after 55 seconds. No
second turn was attempted: the runner was stopped and pairing again
would register a third client.

## Phase A rerun 7 continuation — disposable project lifecycle

The operator clarified that DN-295 had applied the ambient-rights rule
too broadly. The installed host CLI created and soft-deleted the one
authorized disposable project. Its advertised command group lacks
`project list`; removal was acknowledged by the CLI.

The required count-only canary scan targets the T3 log directory, which
the continuation explicitly prohibits reading. Stopped before issuing
credentials or starting a daemon or paid turn. No MCP entry, OAuth
client, test session, env file or thread was created. No restart.
Final inventory: 11 sessions versus 13 at baseline; three disappeared
and one appeared, all labeled `t3 thread cli`. Zero active pairing codes.
Cursor turns: 0/4 here, 1/6 overall.

## Phase A rerun 7 — stopped before project creation

Base `3bd787b7`. Reused HBoard and runner `0.1.0`, schema 21, and
checked T3 `0.1.14-nightly.20261205.5748`. The two-client allowance
resolves DN-288. The next preflight found no way to bind project
creation to a fixture credential. The CLI and host project tool use
ambient authorization, and the two writer bearers are reserved for MCP
entry add and removal. Stopped under the no-ambient-rights rule
(DN-295).

Baseline and final: 13 sessions, identical IDs, and zero active pairing
codes. No OAuth clients, bearers, test sessions, projects, threads,
daemon or MCP entry were created. No removal or bearer `401` applies.
Steps 3–9, including tool visibility, leases and runner revocation,
were not exercised. No restart or handoff. Cursor turns: 0/4 here,
1/6 overall.

## Phase A rerun 6 — stopped at runner client preflight

Base `c7d5af77`; HBoard `0.1.0`, schema 21; T3
`0.1.14-nightly.20261205.5748`. The isolated local fixture passed
`hboard daemon --check`. The T3 baseline had 12 sessions and no active
pairing codes.

The owner accepted one residual public writer client, with an exception
for a second writer client only if removal cannot reuse the first. The
pinned runner's `pair` function independently registers a public OAuth
client for its approval-required session and exposes no way to supply
an existing client ID. Even with writer reuse, live qualification would
therefore leave two clients. Revoking sessions would not delete those
clients (DN-287). See DN-288.

Stopped before creating a live daemon, T3 project, OAuth client, code,
bearer, session or MCP entry. No add or removal was necessary; there are
no bearer `401` results, tool or lease results, or handoff. No restart.
Final readback: 12 sessions, identical IDs to baseline, and no active
pairing codes. Cursor turns: 0/4 here, 1/6 overall.

## Phase A rerun 5 — stopped at cleanup preflight

Base `f5ffcb72`; installed T3 CLI `0.1.14-nightly.20261205.5748`.
The four-scope pairing recipe addresses the previous consent refusal, but
does not provide OAuth client deletion. `t3 auth --help` exposes pairing,
session and device management, not OAuth client removal. Neither PL-119
nor PL-131 verifies a supported way to delete a registered client.
Session revocation and a subsequent `401` would not verify client deletion.

No client, pairing code, bearer, project, thread, MCP entry, daemon or
environment file was created. No removal or revocation readback was needed
for this attempt, and no session baseline or canary scan was collected.
Paid turns: 0/4. Tool visibility, join/claim/submit, re-offer, duration
limit and runner revocation were not exercised. T3 was not restarted.
Resume once client deletion can be verified, or use PL-131 §3 with
separate owner authorization for local staging.

# Phase A, rerun 4 — live OAuth writer consent refused

The follow-up used a fresh MCP OAuth client (registration HTTP `201`),
PKCE S256 and a five-minute pairing code scoped to `orchestration:read`
and `orchestration:operate`. Consent with `access: "full-access"` returned
HTTP `400`: “That pairing code cannot grant this access. It has not been
used, so choose an access level it grants, or create a code with the
standard scopes.” The response did not explicitly require
`settings:write`. Per the stop rule, no broader scope or second route
was attempted.

The unused pairing code was revoked (exit `0`); the final pairing list
was empty. No bearer was issued, so no same-bearer `401` was applicable.
Session snapshots had 15 entries each, with no added or removed IDs.
The unused OAuth client registration was not deleted; no supported
deletion route was verified. No paid turn, project or MCP entry was
created, and there was no post-add session checkpoint.

## Initial operator credential assessment

Base: `78db85c7`. Live CLI: `0.1.14-nightly.20261205.5748`.
The operator authorized a fresh, short-lived full-access credential for
each project-scoped MCP write window (add and remove). The available
MCP writer has no argument to bind it to a fresh operator bearer.
The host CLI can issue a TTL-bound session, but PL-116 found that
credential class rejected by `/mcp`; PL-119 verified the separate MCP
OAuth exchange under supervision, not a TTL-bound full-access writer.
Neither the ambient caller nor changing an existing client ceiling
substitutes for the authorized credential.

Stopped before registration: zero paid turns, projects, entries or
credentials created. No removal or same-token `401` applies. Tool
visibility, board actions, re-offer, duration enforcement and runner
revocation remain unverified in this rerun.

# PL-112 — Live T3 qualification, phase A (2026-12-06)

**Live qualification remains pending.** Rerun 2 stopped before pairing
with 0/5 phase-A paid Cursor turns (0/6 overall). The operator imposed
the `reasoning=low` requirement for that rerun; the owner did not set a
model or reasoning level. DN-273 lifts the requirement for rerun 3:
the runner selects `cursor/gpt-6.2-sol` and leaves model options to T3.
The effective default reasoning level is unverified.

## Phase A rerun 3 continuation at `48199f59`

| Step | Live evidence |
|---|---|
| 1 — Build | Reused the isolated binaries described below. |
| 2 — Setup | Test daemon validation and startup succeeded after adding the mandatory terminal human gate behind the sole claimable builder step. The runner queue preflight exited `0` and returned one claimable step after correcting the model-family identifier (`E-RUN-010` on the first attempt). |
| 3 — Project MCP | The disposable project used a project-local MCP entry and an in-memory canary delivered to the shim through a private local socket. Cursor could read the config as a file but reported that no HBoard tools were available. No join or claim was observed. This does not establish why the SDK did not expose the tools. |
| 4 — Pair and drive | Two unused setup pairings were revoked after fixing the fixture's JSON parsing. The runner then got far enough through OAuth and MCP initialization to dispatch a real Cursor turn, establishing acceptance of its build and protocol pins; individual HTTP statuses were not captured. The turn used `cursor/gpt-6.2-sol`, with no explicit model options. Readback showed **running → completed**, with no active run afterward. The runner journal emitted `E-RUN-132`: live T3 returns `mcp:launch:<hash>`, which the adapter's post-launch ID validator rejects. |
| 5–6 — Idle and stop | No live session was retained by the runner, so neither the idle mapping nor duration interrupt was exercised. The turn completed normally before the 45-second bound. The runner and test daemon were stopped via SIGTERM. |
| 7 — Handoff | The retained step `step-5d7db198cdc747f4` is `queued`, with no lease owner; it is not a restart-recovery fixture. No restart was attempted. |

One paid turn (1/5 phase A, 1/6 overall), on
`mcp:launch:444154f147ab48a8f44c72350e6084a36a3d9dc314a3c0ce471c59c8e117865a`.
Token counts were not observable in thread readback. Generation took
15.714 seconds. No second turn was sent.

The 10 authentication session IDs matched before and after, and the final
pairing count was zero. No revocation warning was emitted. The runner only
logs a warning if revocation or the same-bearer `401` check fails; there is
no affirmative HTTP `401` record in this run. Canary matching lines: zero
in test logs and zero in T3 logs. The disposable project was soft-deleted,
and its thread returned `thread_not_found` on readback. Physical purge was
not verified; inert OAuth clients were not deleted.

## Phase A rerun 3 initial preflight at `48199f59`

1. The isolated binary build exited `0`; both binaries reported
   `0.1.0 (48199f59-dirty, schema 21)` because of the documentation edits.
   The T3 CLI reported `v0.1.14-nightly.20261205.5748`. The runner pins
   `0.1.14-nightly.20261205.5748` and MCP `2025-06-18`; neither was
   negotiated live in this rerun.
2. No test daemon, project or role was started.
3. Project-local MCP delivery was not exercised; no global settings changed.
4. No pairing, runner launch, join, claim or submit. No paid turns
   (0/5 for phase A, 0/6 overall), so the usage guard did not trigger.
5. Source preflight found that the adapter reports T3 `idle` as
   `Working` and has no same-thread prompt path. The required idle
   re-prompt cannot be demonstrated with this build (DN-274).
6. No live stop or interruption. The source duration limit requests
   interruption without marking the session terminal; explicit stop
   returns `E-RUN-133`.
7. No lease, thread, or running process to hand off. No restart or phase C.

Both authentication snapshots succeeded, with the same 11 session IDs
before and after; the final pairing count was zero. No bearer was issued,
so no live auto-revocation or same-bearer `401` was observed. No canary
was injected or measured. No test project or thread needed soft deletion.

## Phase A rerun 2 at `ae0e0ce7`

| Step | Evidence / outcome |
|---|---|
| 1 — Build | Isolated `cargo build --locked -p hboard --bin hboard --bin hboard-runner` exited `0`. Both binaries reported `0.1.0 (ae0e0ce7, schema 21)`. CLI: `v0.1.14-nightly.20261205.5748`; source server pin: `0.1.14-nightly.20261205.5748`; MCP pin: `2025-06-18`. No fresh live MCP negotiation. |
| 2 — Setup | Temporary HOME prepared. No daemon, T3 project, or role started: the launch preflight below found a configuration blocker. |
| 3 — Project MCP | Not exercised. No global setting changed, and no conclusion about project-local token delivery can be drawn from this rerun. |
| 4 — Pair and drive | Not attempted. The operator required Cursor `gpt-6.2-sol` with `reasoning=low` for this rerun. The T3 runner `Target` rejects unknown fields and accepts only project ID, provider, model and a duration limit. Its launch payload sends provider and model only. The CLI exposes model options, but launching through it would bypass the runner being qualified. The effective reasoning setting on an optionless runner launch was not verified. |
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
