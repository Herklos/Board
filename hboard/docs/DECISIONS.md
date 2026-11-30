# DECISIONS

Choices made where the spec was silent:

1. **Timestamps without chrono**: hand-rolled civil-date conversion for ISO 8601 strings to avoid an extra dependency. Only second precision is used.
2. **No ORM / no transactions trait method**: the `Store` trait is dyn-compatible (no generics); each engine move is a sequence of store calls. SQLite is still the single writer.
3. **`hboard grants` generates JSON to stdout** in v0 rather than writing a file; the person redirects it.
4. **Scheduled runs enqueue a synthetic record** (`<project>#sched-<id>`); full cron parsing is deferred — the sweeper advances `next_fire_at` by 24h as a placeholder.
5. **UI login**: the UI secret is checked via an `hboard_ui` cookie; v0 has no login page, the secret is pasted via cookie in real deployment.

## Deviations from the original prompt / plan (logged at F0)

- **Pushed to `main`, not `master`**: the repo's default branch is `main`; the prompt said master. Kept `main`, reported here.
- **Built M5 and M6 although out of scope**: they are labelled experimental in docs/CONFORMANCE.md and not extended further.
- **Hand-written stdio shim instead of rmcp**: owner prefers few dependencies; decision to be re-confirmed in F1.4 against the MCP spec.
- **Cron placeholder**: schedules advance next_fire_at by a flat 24h; real cron parsing is F2.3.
- **Cookie-only UI login**: no login page in the first run; F1.3 adds one.

## Documentation check (F2.8, read 2026-11-30)

Read live on 2026-11-30:
- Claude Code permissions: Anthropic docs + guides confirm `permissions.allow`/`ask`/`deny`
  lists with `Tool(pattern)` syntax (e.g. `Edit(src/**)`, `Bash(npm run test:*)`),
  evaluated deny → ask → allow, first match wins. Generated claude-code files match
  this shape: `Edit(<worktree_glob>)` in allow for writers, bare `Edit` in deny for
  non-writers, `Bash(<check>)` scoped only, `mcp__hboard__<tool>` entries in allow.
  No difference found. (Sources: docs.anthropic.com Claude Code settings/permissions
  reference; agentscamp.com and claudefolio.com permission-syntax guides.)
- Codex CLI: openai/codex `docs/config.md` is the config reference; MCP servers are
  declared as `[mcp_servers.<name>]` tables in `config.toml` with `command`, `args`,
  `env_vars`. Generated codex output uses `[mcp_servers.hboard]` with `enabled_tools`
  inside the server table. Difference: the public config.md page fetched on
  2026-11-30 did not show `enabled_tools` inline (page requires sign-in for full
  reference); per community MCP-setup guides the key exists. Flagged for owner
  verification against a signed-in Codex docs page.
- MCP spec (2024-11-05 revision, modelcontextprotocol.info): notifications (messages
  without `id`) MUST NOT be answered; `initialize` result carries the negotiated
  `protocolVersion`; unknown methods get JSON-RPC error -32601, parse errors -32700.
  The shim now conforms: no reply to notifications, ping answered, error codes
  correct, clean exit on stdin EOF.
