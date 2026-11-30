# ARCHITECTURE

## Processes

```
 Computer A                                  Computer B (tailnet)
 +---------------------------------+         +-----------------------+
 | Harness session (Claude Code)   |         | Harness session       |
 |   runs a role skill             |         |   runs a role skill   |
 |        | stdio MCP (JSON-RPC)   |         |        |              |
 |   hboard mcp  (shim)            |         |   hboard mcp (shim)   |
 |        | HTTP + role token      |         |        |              |
 |   hboard daemon  <--------------+--tailnet--------+            |
 |     engine, sweeper, HTTP API,  |         +-----------------------+
 |     web UI, SQLite adapter      |
 +---------------------------------+
```

- **Owner daemon** (`hboard daemon`): the one writer of engine state. Hosts
  every project listed in `~/.hboard/daemon.yaml` (one store + engine per
  project, each loading its own `.hboard/`; with no projects entry a single
  default project rooted at the working directory is used). Binds
  127.0.0.1:7878 by default; a tailnet address serves other machines. `listen`
  accepts port 0 and the daemon prints `listening on <addr>` (the resolved
  address) as its first stdout line.
- **Shim** (`hboard mcp`): started by the harness; speaks MCP over stdio and
  forwards each tool call to `POST /v1/call/<tool>` with the role token. Holds
  no state.
- **Session**: whatever the person opened. Declares harness, model, family,
  team and role at `join`.

## Step lifecycle

queued → leased → verifying → accepted | queued (reject, loop count+1) | held
(on_exhausted: human, hold loop_exhausted:<entry>) | failed (on_exhausted:
fail); leased → awaiting_approval (request_approval, or a gate entry) → queued
or accepted (UI decision); leased → needs_check (lease expiry or 40 min
inactivity); verifier may claim a needs_check or verifying step to inspect it.
A step entry whose role has independent_of and which directly follows another
step entry is the verification stage of that step: it creates no step row of
its own (D4). A run is pinned to a snapshot of its workflow file (C4) and
advances entry by entry: `step` creates the next step row, `gate` creates a
human step + approval (decided only in the web UI, D10), `file` creates one
record per submitted item and starts its run, `land` sets the run to
awaiting_landing (C7). Every move is one SQLite transaction (C2) with an
events row carrying the idempotency key.

## Guards and evidence

Guards are a fixed table in hboard-core (`guards::ALL_GUARDS`), evaluated by
name in one function, `guards::evaluate`. `tests_pass` is **self-reported by
the builder**: the engine checks that the submitted evidence is a JSON object
with `"exit_code": 0` (and `"check"` equal to the role's check command when
roles.yaml defines one), but it cannot check that the command really ran.
The claim is structured and auditable, and the independent verifier still
re-runs the check — that re-run, not the submitted JSON, is what authorizes
acceptance.

## Who writes what

Only the daemon writes engine state, each move in one SQLite transaction with an
events row. Sessions only make outbound calls. The person files items, approves
and releases holds via the web UI or `hboard file` (UI secret cookie; role tokens
are refused on UI endpoints and vice versa).

## Crate graph (workspace since W)

```
 crates/hboard          binary: CLI, grants, daemon (api + web). Deps: axum, tokio, clap + the three crates below.
 crates/hboard-core     engine, domain types, Store trait, config/validator, guards, leases, cron, clock. No tokio/axum/reqwest/rusqlite.
 crates/hboard-sqlite   the SQLite adapter; the only crate using rusqlite.
 crates/hboard-mcp      the stdio shim (lib + standalone hboard-mcp binary). Deps: tokio, reqwest, serde_json only.
```

Enforced by `cargo tree -p hboard-core` and `cargo tree -p hboard-mcp` (see
docs/TEST_MATRIX.md). Store adapters must pass the conformance suite in
`hboard_core::testing` (feature `testing`).
