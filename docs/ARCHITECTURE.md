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
