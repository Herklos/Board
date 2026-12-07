# PL-110 phase 2 — one real ACP agent

HBoard runner from `ea2a8107`, OpenCode `2.4.5`, model `grok-4.3`.
The runner's ACP adapter owned the agent. A disposable loopback daemon
held two queued builder steps. Only the operator's counting proxy held
the provider credential. OpenCode used a placeholder and a loopback
provider endpoint. No product code changed.

The proxy counter is the only cost source. It started at zero requests
and zero dollars. It ended at 29 forwarded requests, 0 refused, not
tripped, largest settled call **$0.0123906**, cumulative
**$0.0676183**.

| Case | Result |
|---|---|
| V1 initialize, `session/new`, MCP claim | **Partial.** Protocol version 1, one `hboard` MCP server entry (`mcp`, `--env-file`, absolute path, empty `env`), one prompt, `stopReason: end_turn`. OpenCode started `hboard mcp` and then rejected `tools/list`: `ttlMs` was missing and `cacheScope` was not `public` or `private`. The board gained no session and both steps stayed `queued`. Eleven proxy requests, **$0.04304935**. |
| V2 `session/request_permission` | **Refusal observed.** One request offered `allow_once` (`once`), `allow_always` (`always`), and `reject_once` (`reject`). The client answered `outcome: selected` with `optionId: reject`. The prompt then finished with `stopReason: cancelled`, journalled `E-RUN-144`. No allow option was selected. A second session repeated the same selection. |
| V3 `usage_update` | **Snapshot, not a daily sum.** The tool-search turn reported `used: 10142`, `size: 1000000`, and a cost amount equal to the proxy total then (`0.04304935`). Two later short turns on one runner reported `used` 4073 then 4035. A permission turn reported 4084, its repeat 4080, and the shutdown turn 4117. The value does not grow across turns and is not the proxy request count. `daily_tokens` still compares against this snapshot. Turns that were cancelled at the deadline reported no `usage_update`. |
| V4 `session/cancel` | **Local cancel only.** With `max_seconds: 8`, four turns each settled one proxy request of about **$0.00025** and then ended `stopReason: cancelled` after the adapter sent `session/cancel`. No further request arrived for that turn. The prompt had asked for a long essay; the settled calls stayed small, so no long generation was observed. Because the step stayed claimable, the runner started another turn about a second later. Those later requests are new turns. This does not show the provider aborting an in-flight generation. |
| V5 stop | **Process group empty.** After the runner stopped a turn that had reached `end_turn`, no process remained in the launched process group. |

## What stayed unverified

- Join and claim through the live MCP server.
- Claude ACP and Codex ACP.
- Cancel of a generation that was still streaming. Every cancelled turn
  had already settled its single small request.
- Provider-console billing. The dollars above are the proxy counter.
- That the agent's own grandchildren always remain in the process group
  beyond this one stop.
- Direct outbound blocking. The agent was configured with the loopback
  endpoint; no separate network policy was applied.

## Product defects, not changed

`tools/list` entries are only `name`, `description`, and `inputSchema`
(`crates/hboard-mcp/src/tools.rs`, the object built for each tool).
OpenCode `2.4.5` rejected that result and never exposed `join` or
`claim_next`. Proposal: add the numeric `ttlMs` and the `cacheScope`
value (`public` or `private`) that this OpenCode build requires, if
OpenCode ACP is a supported peer.

The ACP child receives the runner queue token in the MCP env file
(`crates/hboard/src/runner/drive.rs`, the `acp` branch of adapter
construction). Join rejects a role that does not match the token
(`crates/hboard-core/src/engine/machine.rs`, the role comparison in
join). This run never reached join, so that mismatch was not observed.
Proposal: give the MCP file a token for the mapped role, distinct from
the runner queue token.

No workspace test suite, packaging, or production daemon was used.
