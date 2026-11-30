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

- **Owner daemon** (`hboard daemon`): the one writer of engine state. Owns the
  board per project: workflow engine, queue, leases, sweeper, HTTP API, web UI.
  Binds 127.0.0.1:7878 by default; a tailnet address serves other machines.
- **Shim** (`hboard mcp`): started by the harness; speaks MCP over stdio and
  forwards each tool call to `POST /v1/call/<tool>` with the role token. Holds
  no state.
- **Session**: whatever the person opened. Declares harness, model, family,
  team and role at `join`.

## Step lifecycle

queued → leased → verifying → accepted | queued (reject, attempt+1) | failed
(loops exhausted); leased → awaiting_approval (request_approval) → queued (UI
decision); leased → needs_check (lease expiry or 40 min inactivity); verifier
may claim a needs_check step to inspect it.

## Who writes what

Only the daemon writes engine state, each move in one SQLite transaction with an
events row. Sessions only make outbound calls. The person approves via the web
UI (UI secret cookie); role tokens are refused on UI endpoints and vice versa.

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
