# 12. OpenCode through `opencode serve` as a harness

Status: PL-88 implements the runner-side adapter and fake-server coverage. Queue wiring, real-provider validation and the later phases remain separate. This plan was written on 2026-12-05 and aligned the same day with [13-domains.md](13-domains.md), which the owner validated: three generic roles (manager, executor, validator) and work organised by domain. Written after the owner chose `opencode serve` over a CLI-and-hooks setup (2026-12-04) and after the PL-87 spike ran (`docs/notes/PL-87-opencode-serve.md`).

This plan turns the OpenCode section of [11-session-adapters.md](11-session-adapters.md) into work. Plan 11 says why `drive` exists and what the runner is; this plan says what the `opencode` adapter does, in what order it is built, and what must be true before it runs unattended.

## How this plan fits plan 13

Plan 13 replaces the role-per-area setup with three roles, `manager`, `executor` and `validator`, and moves the differences between areas into domains. For this adapter that means:

- **An instance is a role plus a domain profile.** One runner entry names a role and the domains it serves. The session is limited to those domains: the token carries the allowed set and the instance narrows it at join with `HBOARD_DOMAINS` (plan 13, option D). The runner never widens it.
- **The profile is where HBoard's limits stop.** HBoard limits its own tools and record kinds. Shell, network and credentials belong to the OpenCode profile of the instance, so an `ops` executor and a `code` executor are two instances with two profiles (permission rules, worktree, credential names present in the environment), not two roles.
- **Few agents.** The default is one instance per role, serving the domains whose profiles are alike. A second executor instance exists only when a domain needs different credentials or permissions (Ops needing deploy credentials is the example).
- **One session, one domain set.** The runner starts a session for the domains of the work it found in the queue and does not mix contexts between domains inside one session.
- **Domain config feeds the instance.** The domain's `skills`, `mcp` and `credentials` names (plan 13) tell the config writer which skill text to hand the role, which MCP entries to write and which environment variable names must exist. A missing credential name stops the instance with a code before it starts.

## Why OpenCode, in one paragraph

OpenCode is one agent program that talks to many model providers, so one adapter gives HBoard roles that run on Claude (API key), OpenAI, local models and others, with the same tool permissions and the same MCP connection to HBoard. `opencode serve` exposes the session, its events and its permission requests over HTTP, so the runner owns the loop: it starts a session when the queue has work, follows its events, and decides what happens when the session goes idle. No Stop hook is needed, and no model turn is spent while waiting. It does not replace `attach` (a session the owner opens in a terminal), which stays the default.

## What is known (PL-87, OpenCode 1.19.6, no model key)

Seen working, against the real daemon and the real `hboard mcp`, with a scripted local provider:

- The server starts on loopback with basic auth; a request without credentials gets 401.
- The `hboard` MCP server connects, 11 `hboard_*` tools are listed, and `join` and `claim_next` through them reach the daemon and are counted once in the agents endpoint.
- The token set through `{env:HBOARD_TOKEN}` is absent from argv, from the project tree, from OpenCode's logs and from its session database. On macOS, `ps` with the environment view shows it to the same user (see "Security").
- After `kill -9`, a new server in the same directory still lists the old session and accepts a new prompt on it. The old `/event` stream ended with EOF in 18 ms.
- Three servers with three roles ran side by side. Resident memory was large: about 460 to 890 MiB idle and 920 MiB to 1.2 GiB after one short run, per server, on an Apple M4. MCP children are not counted.
- Every call used was on the classic routes (`/session`, `/event`, `/mcp`, `/global/health`).

Not seen, because no key was set: a real provider, how a denied or pending permission behaves, the cost of an idle-then-reprompt cycle, `abort` timing and what it does to a lease, and the field that names the credential provider (needed by the billing guard). These are the first work in phase 0 below. The adapter is not enabled for unattended paid work until they are answered.

## Decisions this plan proposes (for the owner)

1. **Classic routes only**, behind one module of route names. The `/api/...` surface is not used until its parity is shown (PL-87 recommendation).
2. **Version pinned exactly** to `1.19.6` at first. `hboard doctor` reports the server version and the adapter refuses another until someone has run the probe against it. A later range `>=1.19.6,<1.20.0` is a candidate, one patch at a time.
3. **One server per role instance, started on demand and stopped when idle.** Memory per server is too high to keep one per role running all day. The runner starts the server when the queue has work for that role, and stops it after a quiet period (default 60 seconds, configurable). The first request on a new directory can take a minute or more, so the role's worker warms the directory before prompting while other workers can proceed independently. Warmup in progress does not count as a failure.
4. **No unattended `ask`.** The runner renders the role's grants into explicit `allow` and `deny` rules. A pending permission that still appears is denied through `POST /permission/{id}/reply` and recorded.
5. **Raw HTTP from Rust.** A thin client in the `hboard` crate over the classic OpenAPI. No TypeScript SDK, no new runtime, and, if the existing HTTP and SSE code can be reused, no new crate.
6. **The runner is where this lives.** The daemon and the web app never start OpenCode. This is unchanged from plans 09 to 11.

## Design

### Pieces

| Piece | Where | Job |
| --- | --- | --- |
| `opencode` adapter | `hboard runner` | Implements the adapter contract of plan 11: start, status, interrupt, stop, for one role instance |
| OpenCode client | the `hboard` crate, runner side only | Health, create session, `prompt_async`, session messages, abort, permission list and reply, `/event` stream with reconnect |
| Permission renderer | runner side | Turns the effective grants of an instance (its role capped by its domains, plan 13) into OpenCode `allow` and `deny` rules in a config file in the instance's own directory |
| Config writer | runner side | Writes the per-instance OpenCode config: the `hboard` MCP entry with `{env:HBOARD_TOKEN}`, `{env:HBOARD_URL}` and `{env:HBOARD_DOMAINS}`, the other MCP entries named by the domains, the permission rules, the model, and nothing else |
| Doctor checks | `hboard doctor` | OpenCode binary found, version equals the pin, server reachable when running, billing mode declared, the config the runner would write is valid |
| Agents view | web app, read only | Shows "driven by opencode", server up or idle, version, and the exact command that starts the runner |

### Lifecycle of one driven session

1. The runner's queue poll (PL-82) says role R has work in project P for domains D. The cap, cooldown and kill switch of the runner are checked first.
2. If no server runs for R, the runner starts `opencode serve --hostname 127.0.0.1 --port <free>` in R's directory, with `HBOARD_URL`, `HBOARD_TOKEN` and a random `OPENCODE_SERVER_PASSWORD` in the environment only. It waits for `GET /global/health`, warms the directory, and checks `GET /mcp` reports `hboard` connected.
3. It creates a session and sends the fixed initial text (role name, "join and work the queue", nothing else) with `prompt_async`.
4. It follows `/event`. While the session is busy it does nothing. On `session.idle` it asks the queue endpoint again: work left means a fixed re-prompt text; no work means the session ends and the idle timer starts.
5. On `/event` EOF or error it reconnects with backoff, then reconciles against `GET /session/{id}` and the message list before deciding anything. It never assumes the session ended because the stream did.
6. When the idle timer runs out, the adapter aborts the last session and stops and reaps the server. An active session, including one waiting for a human, does not accrue idle time. When the server cap is full, an eligible role waits without counting a failure; the runner does not evict an active server.
7. If the server is gone on runner restart, record a failed session and apply the role's cooldown. The daemon's own sweeper releases any expired lease.

### After restart

The runner checks the private OpenCode state under `~/.hboard/runner/`,
then compares process start time and executable before using the authenticated
loopback API. PL-88 adoption uses a matching listed session without creating
one or replaying a prompt. The runner does not have access to daemon leases.
Doctor warns about the old flat file and never uses it.

### Permissions

- `hboard_*` allowed. Shell and edit allowed only inside the instance's worktree. Everything else denied. No `ask`.
- The rule file is generated from the instance's effective grants every time the server starts; it is never edited by hand and never contains a secret.
- A denied call must fail at once with a reason the agent can read. This is untested (PL-87 question 2) and is the first thing the real-key run checks.

### Security

- Loopback only. Basic auth on every request. The password is derived from the agent token and the port (DN-257, which replaced the random password of DN-201 so that a restarted runner can adopt a server) and is held in memory and in the child's environment only.
- The HBoard token is in the child's environment only. Never in argv, never in a file, never in a prompt, never in a log line. A canary test proves it, as for the other adapters.
- On macOS the same user can read another process's environment through `ps`. That is the runner's local trust boundary: the runner is started by the owner on their own machine, and the plan does not claim more than that. On a shared host, run the runner as a dedicated user.
- Provider credentials belong to OpenCode and to the owner. HBoard never reads, stores or forwards them (rule from plans 09 and 11).
- The prompts HBoard sends are fixed strings. Work content reaches the agent only through MCP tools.

### Billing and terms

- Each adapter instance declares `api_key`, `subscription` or `local` (PL-85).
- Claude models through OpenCode are API key only. Anthropic does not accept subscription sign-in from third-party tools, and the adapter refuses a subscription credential for an Anthropic model.
- OpenAI sign-in through community plugins is not used by HBoard. Not allowed as a configuration.
- The check must not trust the model name in the request. It uses the provider field OpenCode reports for the session. That field is not yet known (PL-87 question 8).

### Server lifecycle settings

PL-91 reads two owner-local runner environment settings:
`HBOARD_OPENCODE_IDLE_SECONDS` (default 60, range 5–86400) and
`HBOARD_OPENCODE_MAX_SERVERS` (default 2, range 1–64). The cap is shared by
all roles in one runner process. Warmup is `GET /config` followed by
`GET /mcp`; it sends no prompt. The runner journal records server RSS in
KiB by PID, at most once per 30 seconds per server.

### Instance configuration (proposed)

In `~/.hboard/runner.yaml`, one entry per instance (a role and the domains it serves):

```yaml
- role: executor
  domains: [code, product]   # narrows the token's allowed domains; never wider
  adapter: opencode
  billing: api_key          # api_key | subscription | local
  model: anthropic/claude-sonnet-4-5
  max_runs_per_day: 20
```

The model string is passed through to OpenCode and is not validated by HBoard. The pinned OpenCode version is a constant in the adapter, not a setting.

### What this does not do

- It does not make OpenCode safe by itself: the permission rules and the worktree are what limit it.
- It does not share a server between instances, because one server has one environment and so one token.
- It does not start anything from the daemon or the web app.
- It does not give token or cost totals unless OpenCode reports them. Totals from `join` and heartbeat are the harness's own claim, as in the telemetry contract.

## Phases and tasks

Phase 0 needs a real model key. Phases 1 and 2 need none: they use a fake OpenCode server in tests.

| Phase | Task | What | Needs | Done when |
| --- | --- | --- | --- | --- |
| 0 | PL-89 | Real-key run of the PL-87 questions that were untested: permissions (denied reason, pending ask, reject), idle and re-prompt token cost, abort timing and lease state, session provider field | An API key in the agent's environment, and the owner's go for paid calls | `docs/notes/PL-87-opencode-serve.md` has every question answered yes or no with output, and states the provider field name |
| 1 | PL-83, PL-85 | Runner skeleton and billing guard (already in plan 11). The adapter contract and the fake adapter exist before OpenCode code | None | As in plan 11 |
| 1 | PL-88 | `opencode` adapter on the classic routes with the lifecycle above, a fake OpenCode server in tests, exact version pin, canary-token test | PL-83, PL-87 | Fake-server tests for start, health, MCP check, prompt, idle re-prompt, EOF reconnect with reconcile, abort, crash restart, version refusal, permission denial |
| 1 | PL-90 | Done within the daemon's exposed role-level surface: ordered OpenCode permissions and exact config goldens | PL-88, PL-98 | Deny by default with exact grant-free reads; no secrets in output. Domain-effective grants and credential-profile validation remain unavailable to the writer (DN-222, DN-223). |
| 2 | PL-91 | On-demand server: start on queue work, warm the directory, idle stop, caps on how many servers run at once (default 2), memory figure logged per server | PL-88 | Injected-time tests; the cap is never exceeded; a slow first request is not counted as a failure |
| 2 | PL-92 | `hboard doctor` for OpenCode: binary, version against the pin, config validity, billing declaration, reachability when running | PL-88, PL-85 | One test per warning and per refusal |
| 2 | PL-93 | Agents view and runner status: driven by opencode, server up or idle, version, start command | PL-86, PL-88 | Browser check on a fixture world; nothing in the app starts a process |
| 3 | PL-105 | `domains` per instance in `runner.yaml`, sent as `HBOARD_DOMAINS` and checked against the token (also listed in plan 13) | PL-99, PL-88 | A wider request is refused by the daemon and by the runner before start |
| 3 | PL-94 | Real-key end to end on a disposable project: join, claim, work a step, submit, idle, re-prompt, finish, stop; kill the server mid-step and recover | PL-89, PL-91 | A written run report with exact versions, counts and costs; every limit shown to stop the run |
| 3 | PL-95 | Documentation: README section and `docs/` page for owners (install the pinned OpenCode, set a key, write `runner.yaml`, start the runner), and the `attach`-mode recipe (below) | PL-94 | A person following the page alone gets a driven session; docs paths exist |

The `attach` recipe (PL-95) is documentation only: how to open OpenCode in a terminal with the `hboard` MCP entry and a short plugin on `session.idle` that re-prompts while `peek_work` says there is work. It is the fallback for owners who do not want a runner. It adds no code to HBoard.

## Order and gates

Priority (owner, 2026-12-05): this adapter is finished after the `t3` adapter (plan 11) and before the `acp` adapter. Its code tasks do not need a key and can be built in parallel with the `t3` work against the fake server; PL-89 and PL-94 wait for the key.

1. PL-83 and PL-85 first; they are shared with every adapter. PL-96 to PL-99 of plan 13 come before PL-90 and PL-105, because the instance model depends on domains.
2. PL-88 and PL-90 together; PL-89 can run in parallel as soon as a key exists.
3. PL-91 to PL-93.
4. PL-94, which is the gate before anyone turns the adapter on for work that costs money. Until it is done, the adapter's billing guard refuses `api_key` mode unless the role entry carries an explicit `acknowledged_untested: true`.

## Open questions for the owner

1. Which domains share one executor instance, and which need their own profile (Ops with deploy credentials is the likely second one)?
2. Where does the runner run: your Mac, a dedicated machine, or a Hetzner host? It decides the memory budget (about 1 GiB per active role) and whether a dedicated user is needed.
3. Which provider and which key for PL-89, and what spend cap for the real-key runs?
4. How many instances should be able to run at once? The proposal is 2, which fits a 24 GiB laptop with room to spare.
5. Is `acknowledged_untested` an acceptable stop-gap, or should the adapter stay off until PL-94?
6. Should the `attach` recipe be shipped at all, or is `drive` enough?

## Risks

- OpenCode is young and fast moving. The pin and the single route module contain it, but each upgrade costs a probe run.
- Two API surfaces coexist, and the docs describe both. A route that exists in the docs may not exist in 1.19.6; only calls shown in the notes are used.
- A large resident footprint per server limits how many roles can be driven at once.
- A provider outage or a rate limit looks like a failing session. The runner's repeated-failure stop and cooldown apply, and the failure is recorded with the provider's own message, not a guess.
- Event streams end on server death and replay is not established. Reconcile against session state after every reconnect.
