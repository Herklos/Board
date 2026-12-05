# 12. OpenCode through `opencode serve` as a harness

Status: planning only. Nothing here is built. Written on 2026-12-05 after the owner chose `opencode serve` over a CLI-and-hooks setup (2026-12-04) and after the PL-87 spike ran (`docs/notes/PL-87-opencode-serve.md`). Task numbers below are proposals until an agent lands them; take the next free number at the time.

This plan turns the OpenCode section of [11-session-adapters.md](11-session-adapters.md) into work. Plan 11 says why `drive` exists and what the runner is; this plan says what the `opencode` adapter does, in what order it is built, and what must be true before it runs unattended.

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
3. **One server per role instance, started on demand and stopped when idle.** Memory per server is too high to keep one per role running all day. The runner starts the server when the queue has work for that role, and stops it after a quiet period (default 10 minutes, configurable). The first request on a new directory can take a minute or more, so the runner warms a directory in the background right after start, and the wait is not counted as a failure.
4. **No unattended `ask`.** The runner renders the role's grants into explicit `allow` and `deny` rules. A pending permission that still appears is denied through `POST /permission/{id}/reply` and recorded.
5. **Raw HTTP from Rust.** A thin client in the `hboard` crate over the classic OpenAPI. No TypeScript SDK, no new runtime, and, if the existing HTTP and SSE code can be reused, no new crate.
6. **The runner is where this lives.** The daemon and the web app never start OpenCode. This is unchanged from plans 09 to 11.

## Design

### Pieces

| Piece | Where | Job |
| --- | --- | --- |
| `opencode` adapter | `hboard runner` | Implements the adapter contract of plan 11: start, status, interrupt, stop, for one role instance |
| OpenCode client | the `hboard` crate, runner side only | Health, create session, `prompt_async`, session messages, abort, permission list and reply, `/event` stream with reconnect |
| Permission renderer | runner side | Turns a role's grants (tools, reads, writes from `roles.yaml`) into OpenCode `allow` and `deny` rules in a config file in the role's own directory |
| Config writer | runner side | Writes the per-role OpenCode config: the `hboard` MCP entry with `{env:HBOARD_TOKEN}` and `{env:HBOARD_URL}`, the permission rules, the model, and nothing else |
| Doctor checks | `hboard doctor` | OpenCode binary found, version equals the pin, server reachable when running, billing mode declared, the config the runner would write is valid |
| Agents view | web app, read only | Shows "driven by opencode", server up or idle, version, and the exact command that starts the runner |

### Lifecycle of one driven session

1. The runner's queue poll (PL-82) says role R has work in project P. The cap, cooldown and kill switch of the runner are checked first.
2. If no server runs for R, the runner starts `opencode serve --hostname 127.0.0.1 --port <free>` in R's directory, with `HBOARD_URL`, `HBOARD_TOKEN` and a random `OPENCODE_SERVER_PASSWORD` in the environment only. It waits for `GET /global/health`, warms the directory, and checks `GET /mcp` reports `hboard` connected.
3. It creates a session and sends the fixed initial text (role name, "join and work the queue", nothing else) with `prompt_async`.
4. It follows `/event`. While the session is busy it does nothing. On `session.idle` it asks the queue endpoint again: work left means a fixed re-prompt text; no work means the session ends and the idle timer starts.
5. On `/event` EOF or error it reconnects with backoff, then reconciles against `GET /session/{id}` and the message list before deciding anything. It never assumes the session ended because the stream did.
6. When the idle timer runs out, or the kill switch is set, or a cap is hit, the runner aborts any busy session, stops the server and removes its temporary files.
7. A crashed server is restarted in the same directory; the old session is continued if the daemon still shows its lease, otherwise a new session starts. A lease the runner left behind is released by the daemon's own sweeper.

### Permissions

- `hboard_*` allowed. Shell and edit allowed only inside the role's worktree. Everything else denied. No `ask`.
- The rule file is generated from the role's grants every time the server starts; it is never edited by hand and never contains a secret.
- A denied call must fail at once with a reason the agent can read. This is untested (PL-87 question 2) and is the first thing the real-key run checks.

### Security

- Loopback only. Basic auth on every request. The password is random per server start and held in memory and in the child's environment.
- The HBoard token is in the child's environment only. Never in argv, never in a file, never in a prompt, never in a log line. A canary test proves it, as for the other adapters.
- On macOS the same user can read another process's environment through `ps`. That is the runner's local trust boundary: the runner is started by the owner on their own machine, and the plan does not claim more than that. On a shared host, run the runner as a dedicated user.
- Provider credentials belong to OpenCode and to the owner. HBoard never reads, stores or forwards them (rule from plans 09 and 11).
- The prompts HBoard sends are fixed strings. Work content reaches the agent only through MCP tools.

### Billing and terms

- Each adapter instance declares `api_key`, `subscription` or `local` (PL-85).
- Claude models through OpenCode are API key only. Anthropic does not accept subscription sign-in from third-party tools, and the adapter refuses a subscription credential for an Anthropic model.
- OpenAI sign-in through community plugins is not used by HBoard. Not allowed as a configuration.
- The check must not trust the model name in the request. It uses the provider field OpenCode reports for the session. That field is not yet known (PL-87 question 8).

### Configuration (proposed)

In `~/.hboard/runner.yaml`, one entry per role instance:

```yaml
- role: builder
  adapter: opencode
  billing: api_key          # api_key | subscription | local
  model: anthropic/claude-sonnet-4-5
  idle_stop_minutes: 10
  max_runs_per_day: 20
```

The model string is passed through to OpenCode and is not validated by HBoard. The pinned OpenCode version is a constant in the adapter, not a setting.

### What this does not do

- It does not make OpenCode safe by itself: the permission rules and the worktree are what limit it.
- It does not share a server between roles, because one server has one environment and so one token.
- It does not start anything from the daemon or the web app.
- It does not give token or cost totals unless OpenCode reports them. Totals from `join` and heartbeat are the harness's own claim, as in the telemetry contract.

## Phases and tasks

Phase 0 needs a real model key. Phases 1 and 2 need none: they use a fake OpenCode server in tests.

| Phase | Task | What | Needs | Done when |
| --- | --- | --- | --- | --- |
| 0 | PL-89 | Real-key run of the PL-87 questions that were untested: permissions (denied reason, pending ask, reject), idle and re-prompt token cost, abort timing and lease state, session provider field | An API key in the agent's environment, and the owner's go for paid calls | `docs/notes/PL-87-opencode-serve.md` has every question answered yes or no with output, and states the provider field name |
| 1 | PL-83, PL-85 | Runner skeleton and billing guard (already in plan 11). The adapter contract and the fake adapter exist before OpenCode code | None | As in plan 11 |
| 1 | PL-88 | `opencode` adapter on the classic routes with the lifecycle above, a fake OpenCode server in tests, exact version pin, canary-token test | PL-83, PL-87 | Fake-server tests for start, health, MCP check, prompt, idle re-prompt, EOF reconnect with reconcile, abort, crash restart, version refusal, permission denial |
| 1 | PL-90 | Permission renderer and config writer from `roles.yaml` grants, with golden files | PL-88 | Golden tests per role shape; a role with no grants produces deny-all except `hboard_*`; no secret in any output |
| 2 | PL-91 | On-demand server: start on queue work, warm the directory, idle stop, caps on how many servers run at once (default 2), memory figure logged per server | PL-88 | Injected-time tests; the cap is never exceeded; a slow first request is not counted as a failure |
| 2 | PL-92 | `hboard doctor` for OpenCode: binary, version against the pin, config validity, billing declaration, reachability when running | PL-88, PL-85 | One test per warning and per refusal |
| 2 | PL-93 | Agents view and runner status: driven by opencode, server up or idle, version, start command | PL-86, PL-88 | Browser check on a fixture world; nothing in the app starts a process |
| 3 | PL-94 | Real-key end to end on a disposable project: join, claim, work a step, submit, idle, re-prompt, finish, stop; kill the server mid-step and recover | PL-89, PL-91 | A written run report with exact versions, counts and costs; every limit shown to stop the run |
| 3 | PL-95 | Documentation: README section and `docs/` page for owners (install the pinned OpenCode, set a key, write `runner.yaml`, start the runner), and the `attach`-mode recipe (below) | PL-94 | A person following the page alone gets a driven session; docs paths exist |

The `attach` recipe (PL-95) is documentation only: how to open OpenCode in a terminal with the `hboard` MCP entry and a short plugin on `session.idle` that re-prompts while `peek_work` says there is work. It is the fallback for owners who do not want a runner. It adds no code to HBoard.

## Order and gates

1. PL-83 and PL-85 first; they are shared with every adapter.
2. PL-88 and PL-90 together; PL-89 can run in parallel as soon as a key exists.
3. PL-91 to PL-93.
4. PL-94, which is the gate before anyone turns the adapter on for work that costs money. Until it is done, the adapter's billing guard refuses `api_key` mode unless the role entry carries an explicit `acknowledged_untested: true`.

## Open questions for the owner

1. Where does the runner run: your Mac, a dedicated machine, or a Hetzner host? It decides the memory budget (about 1 GiB per active role) and whether a dedicated user is needed.
2. Which provider and which key for PL-89, and what spend cap for the real-key runs?
3. How many roles should be able to run at once? The proposal is 2, which fits a 24 GiB laptop with room to spare.
4. Is `acknowledged_untested` an acceptable stop-gap, or should the adapter stay off until PL-94?
5. Should the `attach` recipe be shipped at all, or is `drive` enough?

## Risks

- OpenCode is young and fast moving. The pin and the single route module contain it, but each upgrade costs a probe run.
- Two API surfaces coexist, and the docs describe both. A route that exists in the docs may not exist in 1.19.6; only calls shown in the notes are used.
- A large resident footprint per server limits how many roles can be driven at once.
- A provider outage or a rate limit looks like a failing session. The runner's repeated-failure stop and cooldown apply, and the failure is recorded with the provider's own message, not a guess.
- Event streams end on server death and replay is not established. Reconcile against session state after every reconnect.
