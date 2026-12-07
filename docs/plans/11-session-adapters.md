PL-133: OpenCode accepts `adapters.<name>.max_seconds` (1–600 seconds,
default 600) and optional `projects.<project>.<role>.limits.daily_tokens`
(positive integer). Doctor reports the settings. A guard hit requests abort
and closes the runner turn locally (`E-RUN-139` for time, `E-RUN-140` for
reported tokens). Starts at the token cap are deferred until UTC rollover.
Cost is logged only, and adapter completion does not confirm a board
submission. See DN-331–333. The
[PL-94b live trial](../notes/PL-94b-opencode-real.md) verified submission
to review, both guard codes, token admission after runner restart, and
OpenCode child relaunch with an active lease and no replay (DN-342).
It did not verify automatic continuation after the crash or provider-side
termination after abort.

PL-112 phases B and C verified a restart with no active thread (threads, sessions and settings unchanged) and the runner's 20-second limit against the host (`interrupted`, `E-RUN-137`). A leased step is not claimable after a daemon restart (`needs_check`). Restart during an active thread, and whether the model stops after an interrupt request, are still unverified.

PL-112 phase A rerun 8 verified `oauth_client_id_env` on the live runner:
it rejected the old writer client with `E-RUN-138` against an empty
queue. A replacement client registered with the runner callback served
both the approval-required runner and the short-lived full-access
writer. These are separate sessions, not shared bearers (DN-311).
The live runner re-offered the same role queue on a new supervised
thread after cooldown, without a new pairing or runner restart. Both
turns completed before the duration bound; no remote interruption was
verified (DN-312).

PL-112 phase A rerun 6 did not stage a live MCP entry because the runner
would register a separate OAuth client that remains after revocation (DN-288).
For rerun 7, export the existing writer client ID and set
`oauth_client_id_env: VAR_NAME` on the T3 adapter instance, using the
variable name only. The runner reuses that ID for PKCE S256 (DN-289).
Doctor checks the variable locally without contacting the server. An
absent or empty configured value fails with `E-RUN-134`; a rejected
authorization or token request fails with `E-RUN-138` without registering
another client. Omitting the option retains dynamic registration.
See DN-311 for the live qualification of client reuse and refusal.

PL-112 rerun 7 continuation verified project-scoped MCP delivery on
supervised Cursor and same-bearer `401` after revocation (DN-296).
The live runner recorded `E-RUN-137`; the remote interruption outcome
and re-offer on a new thread remain unverified.

PL-112 rerun 7 stopped at project authorization preflight (DN-295). No
writer or runner session was issued; live revocation remains unverified.

PL-112 phase A rerun 6 did not stage a live MCP entry: the runner
registers a separate OAuth client that would remain after revocation (DN-288).
Writer session revocation is distinct from OAuth client removal; the
latter was not verified on the pinned build.

# 11. Session adapters: `attach` (default) and `drive`

Status: planned. Rust agents only. Written on 2026-12-03 after the owner asked (a) to rename the current default to `attach` and leave room for several adapters, and (b) to study T3 Code instead of OpenCode as the first driving adapter. Only PL-81 (the naming) is approved. The owner's real goal is that nobody has to relaunch sessions by hand; the section "Before building a runner" lists what Claude Code already offers for that, and the runner stays on hold until those have been tried.

## A naming collision to settle first

In the code, "harness" already means the agent program: `Session.harness` holds `claude-code` or `codex`, the daemon config has `max_leased_per_harness`, and a workflow step may filter on `harness`. The new idea is a different axis: how a session gets started and kept busy. To avoid two meanings for one word, this plan says **session adapter** for the new axis and keeps **harness** for the program. A second collision: `GET /v1/settings` already reports `"adapter": "sqlite"` for the storage adapter, so the JSON key for the new axis is `session_adapter`, never `adapter`. The owner may overrule the words (open question 36); the cost of renaming later is a few strings.

## The two modes

| | `attach` (default, today) | `drive` |
| --- | --- | --- |
| Who starts the agent | the owner, by hand, in a terminal | `hboard runner`, a separate process the owner starts |
| How work reaches the agent | the agent pulls through the MCP shim (`join`, `claim_next`) | the runner notices claimable work and starts a fresh session; the agent still pulls through the same MCP shim |
| Idle cost | the harness's Stop hook and `wait_for_work` (plan 10) | none: the runner waits itself, no model turn |
| Session identity | one token may hold several sessions (open problem in plan 10) | the runner knows which session it started |
| Context | long, compacted | one session per work item or per short batch |
| What does not change | gates, approvals, claims, leases, evidence, tokens | the same |

`attach` is not removed or reduced. It becomes the explicit name of what exists, and it stays the default for every role. Documents, the Agents view and `hboard doctor` say `attach` where they say nothing today.

## Before building a runner: what Claude Code already offers (read 2026-12-03)

The aim is that nobody relaunches sessions by hand. For Claude Code, Anthropic's own features cover most of it, with the unmodified binary and no HBoard code:

- **Background sessions.** `claude --bg "<prompt>"` (or `/bg` in an open session) runs a session under a supervisor process that survives closing the terminal, restarts a crashed session process, preserves sessions across sleep, and gives each session its own git worktree. Limits from the docs: a finished or waiting session left unattached for about an hour may have its process stopped, and replying or attaching resumes it from disk (pinning with `Ctrl+T` keeps it running); shutting down the machine stops them, and a session stopped within 48 hours restarts from its saved conversation on attach or reply. `claude agents`, `claude respawn <id>`, `claude stop <id>` manage them. The feature is a research preview.
- **Desktop scheduled tasks.** A task starts a fresh session on a schedule, on the owner's machine, with local files and MCP servers from config files, and a permission mode per task. It fires only while the Desktop app is open and the computer is awake; a run skipped by sleep gets one catch-up run for the most recent missed time; a run is skipped if the previous one is still going. The forms allow an hourly minimum; asking Claude to set it allows one minute. Cloud tasks cannot reach a daemon on the owner's machine (fresh clone, no local access), so they do not fit.
- **Automatic continue after a usage limit.** In interactive sessions signed in with a claude.ai plan (v2.1.234 or later, on by default), Claude waits for the limit to reset and continues on its own.
- **The landed work loop (plan 10).** The Stop hook, `wait_for_work` and the per-role limits, landed on 2026-12-02 (PL-70 to PL-74), keep a session claiming until the queue is empty and a reviewer waiting up to 30 minutes.

Together this suggests a no-code setup for Claude roles: one background session per role (`claude --bg` with the role's enrolled settings), plus one scheduled task per role that starts a fresh session when none is alive and ends quickly when the queue is empty. This is a hypothesis, not a result.

Not verified: whether the Stop hook and the per-role settings apply in a background session; whether the HBoard token variable reaches a session started by the Desktop app (it is inherited from the harness environment today and is never written to a file); whether an idle reviewer stopped after an hour is woken by anything other than a person or `claude respawn`; whether usage-limit auto-continue applies to background sessions; what Codex offers. The first field test (a task for PL-77) answers these before any runner code exists.

## Rules that do not change

- **The daemon and the web app never start a process.** A request that spawns a program on the host would be a remote-execution surface for anyone holding a stolen session (same rule as plan 09). Only a separate, owner-started `hboard runner` may drive an adapter, and the runner only runs on a machine the owner chose.
- **HBoard never reads, copies, stores or forwards a provider credential**, and never puts a token in a prompt. A prompt is stored by whatever drives the agent, in its database and transcripts.
- **MCP stays the only tool interface to HBoard**, so every guard works as today. The runner cannot claim, submit, approve or write content. It starts sessions; the agent does the work and goes through the gates.
- The runner has a kill switch (a file and a command), a cap on starts per day and per role, a cooldown after a failure, and stops after repeated failures.

## The adapter contract (small on purpose)

A trait in a new module of the `hboard` crate, not in `hboard-core`, so the daemon binary path does not link driving code. Proposed shape for the agent to refine:

- `id()`, and `capabilities()`: can start, can report status, can interrupt, can stop, which billing it uses (`api_key`, `subscription`, `local`), which harness programs it can run.
- `start(spec) -> SessionRef`, where `spec` carries the role, project, working directory, and a short fixed initial text taken from `roles.yaml` (open question 31 of plan 09 applies: no free text from the daemon).
- `status(ref) -> working | waiting_for_human | done | failed(reason)`.
- `interrupt(ref)` and `stop(ref)`.

Adapters, in the order I would build them:

| Adapter | Kind | Status in this plan |
| --- | --- | --- |
| `attach` | passive: the harness connects to the daemon | exists today; only renamed and made explicit |
| `t3` | drive, through T3 Code | PRIORITY 1 (owner, 2026-12-05): spike PL-80, then PL-84; T3 Code is already installed and signed in on the owner's Mac mini |
| `opencode` | drive, through `opencode serve` (HTTP and SSE) | built to completion as the second adapter (PL-88 to PL-95, plan 12); the real-key tasks wait for the owner's key |
| `acp` | drive, through the Agent Client Protocol over stdio | LATER (owner, 2026-12-05): study PL-110, then PL-45 |
| `command` | drive, by spawning an official CLI | plan 09, on hold |

## What T3 Code is, from what I read on 2026-12-03

Sources are the repository page and four pages of its `docs/user` folder, plus two third-party MCP servers for it. I did not read its source code.

- An MIT-licensed "control plane for coding agents". It runs agents on the owner's machine and gives desktop, web and phone clients one interface. Providers listed: Claude Code, Codex, Cursor, OpenCode, Grok Build, Antigravity, Kiro, Pi, Muse Code, fx, and any ACP agent.
- Its FAQ says it drives Claude "through Anthropic's Agent SDK", needs the official CLI installed and signed in on the host, and does not resell tokens. It states it is "within the TOS". That is the project's claim, not Anthropic's.
- **Official outside-agent surface:** a remote MCP server at `https://<environment>/mcp` (HTTPS, or `localhost` when the agent runs on the host), authenticated by OAuth. A client can read projects and threads, start and message threads, list providers and models, and stop threads. Three permission modes: Read only (the default), Supervised, Full access; a thread started by an outside agent cannot exceed the chosen mode. Sign-ins last 30 days, then need a new approval, which needs a pairing code or an administrator's browser. The page documents no other API for starting threads.
- **Unofficial surfaces:** a third-party MCP bridge uses an HTTP JSON API under `/api/orchestration/*` with a bearer session from `t3 auth session issue`, and says live push is WebSocket-only. Another bridge targets "T3 Code Nightly (orchestration protocol 2)", says the protocol is internal and may change between nightly builds, and refuses to connect on a different version.
- Headless: `t3 serve` and `t3 up`. Pairing links and sessions have scopes (`orchestration:read`, `orchestration:operate`, `terminal:operate`, `filesystem:*` and others); by default a token gets every permission, so the runner would ask for the narrowest set.
- Stability: the repository says it has limited review capacity and no versioning policy is stated on the pages I read.

### Fit with HBoard

Good: the owner already runs T3 for several providers; a driven session shows up in T3's own app and phone client; HBoard writes no per-harness launch code.

Hard parts, none solved yet:

1. **How the HBoard token and MCP config reach the thread.** The thread runs inside T3, not in a shell HBoard controls. The token must not go through the prompt. It has to come from the environment or a config the thread's harness reads. Whether T3 passes environment variables and project MCP settings to a thread, and whether the harness's Stop hook fires under the Agent SDK, is not documented on the pages I read. This is the first thing PL-80 tests.
2. **Authentication from a headless runner.** The official route is OAuth with a 30-day re-approval, which is a manual step. The unofficial route is a bearer session on an undocumented API. The spike picks one; I lean to the official MCP route because it is the supported surface and the runner shares the host (so `localhost` works), at the price of an OAuth client in Rust.
3. **Approvals.** I could not find what Supervised mode asks a human to approve. If a driven thread stops on T3 prompts, unattended work stalls on a second approval system next to HBoard's own.
4. **A moving target.** The official surface is documented but young; the richer ones are internal. The adapter pins a protocol version, refuses others, and `hboard doctor` reports it, as the third-party bridge does.

## Terms and billing (read on 2026-12-03)

- Anthropic's legal page says OAuth sign-in is "intended exclusively" for ordinary use of Claude Code and native apps, that developers building products on Claude (Agent SDK included) should use API keys, that third parties may not offer Claude.ai login or route requests through plan credentials, and may not "collect, store, or intermediate" Claude.ai credentials. It also says an end user may sign in to the unmodified Claude Code binary with their own subscription, including on a platform that hosts it, and that plan limits assume "ordinary, individual usage".
- Anthropic's support article on the Agent SDK says SDK, `claude -p` and third-party app usage still draw from subscription limits, that changes announced for 15 June 2026 were paused, and that Max, Ultra and Team plans got monthly API credits on 7 October 2026. Billing for programmatic use has changed several times in 2026, so check it again before relying on any of this. The page does not address unattended loops.
- What this means here: HBoard touches no credential in either mode, which is the part HBoard controls. Driving through T3 does not make unattended work on a subscription safer than a `claude -p` loop would be; the grey zone of plans 09 and 10 is unchanged. The conservative default stays: the runner refuses unattended Claude on a subscription unless the owner opts in per role, and warns that the limits assume ordinary individual use.

## The runner

The exact per-role subscription refusal is:

> E-RUN-022: Unattended Claude on a subscription raises an unresolved Anthropic terms-of-service question (plans 09 and 11). Review the current terms and, if you decide to proceed, set subscription_optin: true on this role.

OpenCode (until PL-94) and T3 (until PL-112) also require
`acknowledged_untested: true` per role for unattended runs in any billing mode.
`local` adds no billing restriction and remains visible in doctor.

The PL-83 skeleton is built with `cargo build -p hboard --bins`. Keep the
`hboard-runner` executable next to `hboard`; `hboard runner` dispatches to it
without linking the driving module into the daemon. The command validates
the owner configuration, checks queue access, and prints one count per
project/role without starting a session. The standalone stop command works.

The separate `queue: {url: ..., token_env: ...}` section gives the daemon
origin and the name of the environment variable holding the runner token.

The owner config maps `adapters.<name>` to `url`, required `billing` (`api_key`,
`subscription`, or `local`), optional adapter `kind` (defaults to the instance
name), optional `version_pin`, and optional `secret_env` (a variable name only).
`projects.<project>.<role>` supplies `adapter`, `harness`, absolute `cwd`,
`team`, `model_family`, optional `domains`, and optional `limits` with
`daily_starts`, `cooldown_seconds`, and `consecutive_failures` (20, 300, and 3
by default). Startup text is a fixed sentence using the matching role key in
the working directory's role declaration. Counts and daemon payloads cannot
supply prompt text.

`hboard doctor` invokes the sibling `hboard-runner doctor`, or reports that
the runner is not installed. Runner doctor reports role limits and probes
each valid endpoint with an unauthenticated `HEAD /health`, without redirects.
When `version_pin` is declared, it compares the `X-HBoard-Adapter-Version`
response header without printing either version value.

`hboard runner stop` creates the same owner-local marker as a manual stop
file, `~/.hboard/runner/runner.stop`. Run `hboard runner resume` to clear it after the runner has exited, then `hboard runner run` to start again. A launch with the marker still present reports its path and does not start. A stop
request is not evidence that a session ended. The runner requests interrupt,
then stop, and polls for terminal confirmation. Attempt counters and live
references are recorded in the runner's private intent file (PL-117).

### After restart

The runner reloads each role's UTC quota, breaker and cooldown before queue
admission. An interrupted launch remains charged. Reconciliation checks the
adapter session; the queue credential cannot read daemon leases.

The runner cannot claim, submit, approve, or write board content. Its only
queue interface is a count with a long-poll timeout. The started agent does
its own work through MCP. Lifecycle output is local to the runner journal.

`hboard runner run` (owner-started, foreground or under the owner's own service manager):

1. Reads `~/.hboard/runner.yaml` (owner level, never in a repository): adapter instances with a URL and the **name** of an environment variable for any secret, and a map from `project/role` to adapter, harness program, working directory and limits.
2. Waits for claimable work per mapped role through a read-only queue endpoint (below). No model runs while it waits.
3. When work exists and the role has no live driven session and is under its limits, calls `start` with the fixed initial text. The agent joins and works through MCP as today, claims until `claim_next` returns none, and ends.
4. Watches `status`; a human wait keeps the session alive without counting as failure. It records sanitized start, end and refusal reasons in the owner-local journal.

The drive registry accepts `fake` (local, no agent subprocess) and `opencode`.
OpenCode starts the pinned local server from `PATH` in a dedicated directory
per role. Its `secret_env` names the enrolled agent's MCP token, not a provider
key or the queue token. The instance URL serves doctor, not the spawned server.

Each role has its own queue cursor. After the role's own attempt fails or its
session terminates, a fresh positive count can offer work again even with an
unchanged version, once cooldown has elapsed and within its cap and breaker.
Without that earlier attempt, an unchanged version still does not offer
another start. Queue credential refusal ends only the affected role.

**The queue endpoint and its token.** The runner needs "is there claimable work for this role" without being an agent. Proposed: a new token kind `runner`, hash-stored like the others, scoped to read-only counts per (project, role, team) and nothing else: it cannot join, claim, read item content or write. Same eligibility code as `claim_next` and `peek_work` (plan 10), so the three cannot disagree. This adds an auth surface and needs the owner's written go (open question 38).

## What this fixes and what it does not

Fixes: idle model turns; hook-based session identification (the runner knows its sessions); context growth; dependence on one harness's Stop hook; starting the right agent for the right role without a person at a terminal.

Does not fix: the subscription grey zone; model quality; a thread stalled on a second approval system; anything about how well a given model follows HBoard's gates (the gates are enforced by code either way).

## Recipes for `/loop` and `/goal` (Claude Code), no code

Both are documented Claude Code features and need nothing from HBoard. They go into the shipped skills, next to the background-session and scheduled-task recipes above, as fallbacks for sessions where HBoard's hooks cannot run:

- `/loop`: session-scoped and time-driven; fires only between turns while the session is open and idle; no catch-up; recurring tasks expire after 30 days; up to 50 tasks; minimum one minute. Suited to waking an idle reviewer. Not a way to chain tasks.
- `/goal`: a session-scoped Stop hook judged by a small model after every turn; it sees only what is in the conversation and cannot run commands; its tokens are billed on top; it needs hooks to be allowed. A condition such as "claim_next returned no step, or stop after 20 turns" works because the tool result is in the transcript.

The deterministic hook of plan 10 is preferred when it works: it costs no tokens and reads the real queue. Task PL-77 in wave H adds the recipes.

## Prior art: AgentWorkforce/relay (read 2026-12-03, on hold)

Source: clone of `AgentWorkforce/relay` at `5105021` (2026-12-02), Apache-2.0. Paths below are under `crates/relay-node/src/relay/` unless noted. Read from module headers and threshold constants, not the whole 97,000 lines. Paul put this aside on 2026-12-03; nothing here is scheduled.

**What relay is today.** Its PTY broker is retired (`CHANGELOG.md` l. 404). A per-machine Rust core (`daemon.rs`) delivers through each harness's own door (`inject.rs`): Claude terminal sessions through Claude Code's internal peer-inbox socket (`claude.rs`, `peer_frames`); spawned Claude as `claude -p` stream-json with stdin held open (`harness/claude.rs`); spawned Codex as a thread on Codex's app-server (`harness/codex.rs`). Codex also gets a Stop/PostToolUse hook that delivers a message inside a running turn (`codex/stop_hook.rs`), the same hook mechanism as plan 10 but for delivery, not looping.

**How it keeps sessions alive over time. It is an OS supervisor plus state reconciliation, not an agent trick.**
- Each spawned agent runs in a transient systemd scope (`spawn/launch/scope.rs`), outside the daemon's cgroup, so `systemctl --user restart` does not kill it. A failed scoped start stops the scope before retrying without one, so there are never two agents. Boot start is a user unit with `loginctl enable-linger` (`docs/headless-server.md`).
- Every 15 s the core observes each spawned agent (`spawn/lifecycle.rs`). Three pieces of evidence are kept apart, each with its date and a 60 s TTL: node reachable, process alive (pid plus kernel start time), harness activity. Expired evidence reads as unknown, never as the last value. An unknown agent keeps its slot.
- Spawns in flight are written to disk before the effect (`spawn/intents.rs`, `spawn-intents.json`, 0600) and settled after a restart (`spawn/recover.rs`): a found agent is kept, anything else is stopped and removed.
- Delivery is acknowledged only after the injection record is on disk; an injection that may have arrived is never replayed, it is recorded in doubt (`delivery.rs`, `inject.rs`).
- Stall detection is read from the harness's own record. For Claude, the tail (256 KB) of the transcript is parsed for `queue-operation` enqueue/dequeue; a message queued with no progress for 10 min is a stall, rebuilt from the transcript after a crash (`claude/inbox.rs`). For Codex: 600 s stall, then steer; interrupt only after 1800 s and only for a relay-spawned session; a steer whose answer was lost blocks further recovery on that snapshot (`codex/stall.rs`, `codex/app_server/recovery.rs`).

**What relay does not do.**
- It does not restart an ended agent. `spawn/reconcile.rs` frees the slot and reports what was left ("ended in the middle of a turn, with N messages not taken"). I found no automatic relaunch of a spawned Claude; a message to a stopped one stays `Waiting` (`harness/claude.rs` l. 192). Only Codex has native resume, for a registered spawn (`codex/router.rs`). Not confirmed by exhaustive search: the absence is in `reconcile.rs`, `lifecycle.rs` and `harness/claude.rs`.
- It does not handle usage limits mid-session. `spawn/usage.rs` publishes per-harness usage windows and `limited_until` so a requester can pick another machine; a host plugin measures it, the core reads no credential.
- It has no work loop. Work arrives as messages; with none, the session sleeps. Its free chat between agents needs a loop guard (`delivery/loop_guard.rs`), which our task queue does not.

**What HBoard could borrow if a runner (PL-83) is built.**
1. A transient systemd scope per launched session, with the fallback above.
2. Separate evidence with TTL (process alive, harness progressing) beside our single `health`.
3. An intent journal written before launching, settled after a restart.
4. "In doubt is never replayed" for every runner action.
5. A transcript tail read to tell whether a turn runs and a stall threshold (10 min is their Claude default). The transcript format is internal to Claude Code, so it is fragile.

**What HBoard should not borrow.** Claude Code's peer-inbox socket (internal, undocumented; relay itself refuses any protocol other than 1); the cloud mailbox and free agent chat; `--dangerously-skip-permissions` as the default for spawned Claude (`harness/claude.rs` descriptor), which contradicts approval before side effects. MCP stays the only tool interface.

**Not read or not verified.** `docs/node-lifecycle.md` (cited by `spawn.rs`, absent from the checkout); `plans/001-adopt-ai-sdk-harnesses.md` is a plan, not running code; the rest of `specs/fleet-delivery.md` (sections 8.4 onward); `specs/mcp-events.md`, `specs/observer-plane.md`.

## OpenCode through `opencode serve` (read and tried on 2026-12-04)

The owner prefers `opencode serve` to a CLI-and-plugin setup and accepts that it is experimental. Why it is the better fit for `drive`: one first-party server runs the same agent for many providers; the runner owns the loop, so no Stop hook and no model turn while waiting; the session, its events and its permission requests are all reachable over HTTP. It does not replace `attach` (a session the owner opens in a terminal), which stays as it is.

**What I ran** (OpenCode 1.19.6 from npm on Linux x64, a local fake provider, no real model, no real `hboard mcp`):

| Question | Result |
| --- | --- |
| Start and auth | `opencode serve --port P --hostname 127.0.0.1` listens; with `OPENCODE_SERVER_PASSWORD` set, a request without credentials gets 401 and basic auth (user `opencode`) gets `{"healthy":true,"version":"1.19.6"}` on `GET /global/health` |
| API surface | `GET /doc` is OpenAPI 3.1 with 162 paths. Two surfaces coexist: the classic one (`/session`, `/session/{id}/prompt_async`, `/session/{id}/abort`, `/event` SSE, `/permission`, `/permission/{id}/reply`, `/session/status`, `/mcp`) and a newer `/api/...` one (`/api/session/{id}/prompt`, `/wait`, `/interrupt`, `/api/event`, `/api/permission/...`) |
| Project selection | A request carries `?directory=<path>`; a new directory is bootstrapped on its first request (config, plugins, their npm install). That first request took about a minute here through a proxy; later ones were immediate |
| MCP token path | A local MCP entry with `"environment": {"HBOARD_TOKEN": "{env:HBOARD_TOKEN}"}` started its command with `HBOARD_TOKEN` set from the server's environment. The token is in no file and not in argv |
| Events | `GET /event?directory=...` streams SSE: `server.connected`, `session.created`, `session.status` (`busy`, `idle`), `session.idle`, `server.heartbeat` |
| Prompting | `POST /session/{id}/prompt_async` returns 204 at once |
| Loop | A plugin on `session.idle` that called `client.session.promptAsync` re-prompted the model twice, as it was told to; the provider saw the second and third user turns. So "keep going while work exists" works with events plus a prompt, from a plugin or from outside |

**Design that follows**

1. One `opencode serve` per enrolled role instance, started by `hboard runner` (never by the daemon), bound to 127.0.0.1, with `HBOARD_TOKEN`, `HBOARD_URL` and a random `OPENCODE_SERVER_PASSWORD` in its environment only. Never `--password` (it lands in argv). A server holds one environment, so one token means one server; several sessions of that role share it.
2. The runner creates a session per work batch, sends the fixed initial text with `prompt_async`, and follows `/event`. On `session.idle` it asks the daemon's queue endpoint (PL-82) and either re-prompts with a fixed text or lets the session end. The caps, cooldown and kill switch of the runner apply. No plugin is needed; a plugin on `session.idle` is the fallback for an `attach` session.
3. No unattended `ask`. The runner renders the role's grants into explicit `allow` and `deny` rules (`hboard_*` allowed, shell and edit scoped to the worktree) before starting the server, because an `ask` with nobody to answer stalls the session. `/permission` requests that still appear are denied and recorded.
4. Rust talks to the OpenAPI over a thin client in the `hboard` crate (no TypeScript SDK, no new runtime). Route names live in one module so the classic surface can be swapped for `/api/...` without touching the adapter. Pin `1.19.x`; `hboard doctor` reports the server version and refuses an unknown major or minor.
5. Billing guard (PL-85): Claude models through OpenCode are API-key only. Anthropic stopped accepting subscription OAuth from third-party tools in 2026 and its legal page says so; the adapter declares `api_key` for Anthropic and refuses a subscription credential for it.

**Not tried:** a real provider; the real `hboard mcp` handshake and tool calls under `hboard_*` allow rules; what a pending permission does to a session over HTTP; behaviour after a server crash or an OpenCode update; memory use of one server per role; the `/api/...` surface beyond its path list.

The work plan for this adapter, with phases, tasks PL-88 to PL-95 and the PL-87 results, is in [12-opencode-harness.md](12-opencode-harness.md).

The [PL-94 paid runner probe](../notes/PL-94-opencode-real.md) verified
join and claim, but the board rejected submission even though the runner
reported that the turn ended. The idle-server stop is not an active-turn
duration cap. Runner start limits do not bound model calls; unattended
paid OpenCode use still depends on PL-133.

## T3 Code, ACP and OpenCode side by side (read on 2026-12-05)

The owner asked whether T3 Code should be supported beside `opencode serve`, and whether something fits better. Desk reading only; nothing below was run. Sources: the T3 Code repository page and its `docs/user/outside-agents.md` and `docs/user/remote-access.md` (stored copies dated 2026-11-24 to 2026-11-28), and the ACP site and registry pages.

| | `opencode serve` | T3 Code | ACP (stdio) |
| --- | --- | --- | --- |
| What it is | one agent program that talks to many model providers | a control plane that starts the official agent CLIs on the host (Claude Code, Codex, Cursor, OpenCode, Grok, others, any ACP agent) | an open protocol between a client and an agent program; registry of about 50 agents |
| What the runner talks to | documented HTTP and SSE, already tried (PL-87) | official: remote MCP with OAuth, and on the host a `t3 thread` command line without OAuth; richer HTTP and WebSocket surfaces exist but are internal | stdio JSON-RPC to one agent program per session |
| Claude billing | API key (a plan sign-in is not usable by a third party) | the official CLI signed in on the host, so the terms grey zone of plans 09 and 10 stays | adapters wrap the official CLI or SDK, same grey zone as T3 |
| Permissions | the runner writes explicit allow and deny rules, a pending ask is denied | modes Read only, Supervised, Full; what Supervised asks is unknown | the agent sends permission requests to the client, which can answer deny |
| Where the owner sees it | HBoard Agents view only | the T3 desktop, web and phone apps, per-thread worktrees | nowhere unless HBoard shows it |
| Memory | about 0.5 to 1.2 GiB per server | one shared server, one agent program per thread | one agent program per session |
| Stability | version pinned to 1.19.6 | young, no versioning policy found, internal protocol may change | open spec, several adapters still young |
| Setup on the owner's Mac mini | needs a provider key and a spend cap | already installed and signed in | nothing installed for HBoard |

Reading of the table, to be tested, not decided:

- **They answer different needs, so both can make sense.** OpenCode is the unattended, multi-model, deterministic route and needs a key. T3 is the visible route on agents the owner already pays for and watches: a driven run appears in the app the owner uses today, which is also how agent threads are started by hand now. The adapter contract is the same four calls, so a second adapter is small if the host command line is enough.
- **The host command line may remove the hardest part.** Hard part 2 above assumed an OAuth step every 30 days. The remote-access page lists `t3 thread` (start, send, show, list), `t3 status --json` and scoped sessions for the host, which a runner on the same machine can call. PL-80 must show whether that is true and whether a thread started this way gets the token and the MCP entry without a prompt.
- **ACP may be the better single adapter in the long run**, because T3 itself lists "any ACP agent" and OpenCode, Claude Code and Codex all have ACP adapters. It has no user interface, and a client has to answer file and terminal requests and permission asks. PL-110 studies it before anyone builds it.
- **T3 as a front for OpenCode is possible** (T3 lists OpenCode as a provider). It adds a layer and removes the explicit permission rules the runner would write, so it is not recommended without a result from PL-80.

Owner decision of 2026-12-05: all three adapters are built in this order: `t3` first (it needs no key and the machine is ready), `opencode` to completion second, `acp` later. The comparison above is kept as the reasoning; no further comparison task is needed. PL-80 decides the authentication route for `t3` before PL-84 starts; PL-110 and PL-45 wait.

### T3 spike follow-up (PL-119, 2026-12-06)

Phase A rerun 4 did not qualify the live writer or the runner. Before
staging the disposable project entry, establish a separate operator MCP
session with the required access, bounded lifetime and verifiable
revocation under unchanged client settings (DN-283). Fresh-client OAuth
consent refused `full-access` with the two orchestration scopes (DN-284).
The pinned profile also requires `settings:write` and `source-control:write`;
it is not a one-project writer grant. Prefer the
[owner-local staging and removal procedure](../notes/PL-131-t3-fullaccess-scope.md)
(DN-285–DN-286). Keep the runner and fixture permissions unchanged; live
delivery and cleanup still need PL-112 qualification.

[PL-119 evidence](../notes/PL-119-t3-code-3.md) verifies a headless loopback OAuth exchange: scoped host pairing credential → consent decision → S256 authorization-code exchange → bearer accepted by `/mcp`. The bearer advertises 30 days; a host session bearer is not interchangeable. This build negotiated MCP `2025-06-18`. Read-only and Supervised list the same interrupt tool, but only the latter passed authorization on a nonexistent thread. Host CLI start/read remain candidates based on PL-80; MCP is the candidate for control, not a verified stop implementation.

The rerun enabled Cursor in disposable settings and allowed normal login lookup with the real HOME. Three threads were created, but the SDK rejected setup before any model call was observed: it required Grok Build sign-in or a configured Cursor API key. CLI reads observed `starting → failed`. An OAuth bearer read a real failed thread before and after restart, then returned `401` after revocation. This verifies readback, not in-flight recovery or token delivery to the harness. Supervised approval delivery, response and timeout, active/normal state transitions, actual interrupt/stop, in-flight recovery, and HBoard `join`/`claim_next` with a valid token remain live acceptance gates.

PL-119c confirms that Cursor can complete Supervised turns on the already
authenticated server. Agent-originated command requests were declined by
Cursor before any approval appeared. The interrupt call on a real run
returned `completed`, which did not distinguish interruption from normal
completion. OAuth revocation returned `200`, followed by `401` on reuse.
No supported per-launch secret injection was verified. See the
[live evidence](../notes/PL-119-t3-code-3.md#pl-119c--serveur-du-propriétaire-sans-redémarrage-2026-12-06).

PL-84 adds `kind: t3` to `drive`. Set `url` to an explicit IPv4 loopback
origin, `secret_env` to the pairing code variable name, and `t3_target` to
`{project_id: ..., provider: ..., model: ...}`. Use a matching role harness
(`claude`, `codex`, or `cursor`) and point its `cwd` at an existing worktree
of that T3 project. Provision the HBoard agent MCP connection in the
target harness in advance; the runner never sends that credential to T3.
The runner observes `HttpQueue`, and the harness still joins and claims
for itself. Billing declarations and per-role opt-ins are unchanged.

The loopback client keeps its bearer in memory and checks build and
protocol separately. Launch requests Supervised mode; the fixture
exercises active and approval-waiting observations. Interrupt is a request,
not proof that work stopped. Stop is unsupported; at `t3_target.max_seconds`
(1–600, default 600) or shortly before local OAuth expiry, the adapter
requests interruption once and ends the session locally with `E-RUN-137`,
without recording a stop (DN-277). Idle or completed ends the turn;
later work launches a new thread (DN-276). A rejected MCP session ID invalidates the
connection without replay. A missing thread does not establish stop.

PL-111 (`doctor`) has a local configuration preflight. It does not pair
or initialize MCP: the observed exchange creates a bearer surviving
restart, and initialization can allocate a session (DN-267). Authenticated
readback and OAuth scope verification remain open. PL-112 must qualify the actual build
field, scoped launch and read wire formats, agent enrollment and claim
without credential leakage, Supervised approval and timeout behavior,
interrupt and stop effects, restart behavior with and without a transport
session ID, and the runner limits on a disposable project.

The disposable profile had no active, authenticated Cursor provider, so no thread was created. Supervised approval delivery, response and timeout, live state transitions, actual interrupt/stop, restart/recovery, and HBoard `join`/`claim_next` with a valid token remain unverified. Keep these as live acceptance gates and do not infer them from schema discovery, a mode name, or a CLI exit code.

### Cursor MCP delivery follow-up (PL-128, static only)

T3 Nightly `0.1.14-nightly.20261205.5748` excludes the `project` source
in the runner’s `approval-required` mode. Cursor SDK `1.5.4` skips
file-based server approval for sources it does load. A per-project CLI
grant therefore cannot fix this launch path. DN-280 recommends supported
turn-scoped inline delivery without changing runner enforcement; a
separately authorized isolated user-profile test is the file-based
fallback. See [PL-128](../notes/PL-128-t3-cursor-mcp-delivery.md). Keep
Phase A delivery and PL-113 unqualified until an actual turn invokes an
HBoard tool and credential cleanup is verified.

PL-129 identifies the pinned inline path: a persistent, project-scoped T3
MCP override feeds the provider session tools independently of Cursor's
project config gate. Stage it only for a disposable T3 project through an
writer explicitly authorized by the owner for PL-112 Phase A. Use
`t3_mcp_server_update` with the disposable project's `projectId`; do not
register a global entry. The MCP update requires `full-access`/`default`
for the writer, not for the runner or target thread. Keep the token out of
T3 settings and argv via a private credential file read by the stdio
launcher (`hboard mcp --env-file <path>`, DN-282). Remove the override and
revoke the credential after qualification. Real registration and the Phase A
rerun remain pending owner authorization.
See DN-281 and [PL-129](../notes/PL-129-t3-mcp-registration.md) for storage,
rollback and verification limits.

## Things I could not verify

The initial PL-112 phase A run was blocked before launch by the build prefix
mismatch (DN-268; see the [run report](../notes/PL-112-t3-run.md)). The
DN-269 rerun built successfully but stopped before pairing because
bearer cleanup was missing (DN-270). DN-271 adds bounded, one-shot
runner revocation and same-bearer `401` verification, tested against
a fake server. Rerun 2 also stopped before pairing: the T3 runner has no
way to specify the operator-required Cursor reasoning option (`low`, DN-272).
DN-273 lifts that restriction; the effective T3 default is unverified.
Rerun 3 stopped before pairing: the adapter maps idle to working and
cannot re-prompt the same thread (DN-274). This was a source finding,
not a live idle outcome. The continuation dispatched one live Cursor
turn, but the runner rejected the returned `mcp:launch:<hash>` ID
(`E-RUN-132`) and Cursor had no HBoard tools (DN-275). No lease exists
for restart qualification.
DN-276 through DN-278 address thread tracking, turn completion, duration
limits and revocation logging in the fake fixture. MCP tool delivery
and live qualification remain open.
SIGKILL cannot run cleanup. PL-113 still depends on successful live
qualification, including project-local agent credential delivery and
verifiable credential cleanup. Restart recovery has not been tested.

- Everything under "Hard parts" for T3 Code, notably environment and MCP passthrough to a thread and Stop hooks under the Agent SDK.
- What Supervised mode asks a human to approve.
- T3 Code's versioning and compatibility policy; whether the OAuth flow supports a headless client without a browser.
- Whether Anthropic accepts T3 Code's statement that it is within the terms. The legal page says an end user signing in to unmodified Claude Code is fine; it does not name T3.
- Whether ACP's Streamable HTTP transport, still a draft, will matter. (OpenCode's server, events and MCP configuration: see the next section.)
- Whether Codex has an equivalent of `/loop` or `/goal`.

`hboard runner` lists the `PROJECT`, `ROLE`, and `CLAIMABLE` columns.
Both `hboard doctor` and `hboard-runner doctor` exit 0 for `ok`,
`info`, and `warn` checks; any `fail` check raises the exit code to 2.
Warnings remain visible in text and JSON, including before the first `hboard up`.
