# PL-110 phase 2b — join, cancel, missing token

HBoard runner from `5b27f5a9`, OpenCode `2.4.5`, model `grok-4.3`.
A disposable loopback daemon held one queued builder step. Only the
operator's counting proxy held the provider credential. OpenCode used a
placeholder and a loopback provider endpoint. No product code changed.

The proxy counter is the only cost source. It started at zero requests
and zero dollars. It ended at 10 forwarded requests, 0 refused, 1 cut
call, 1 call whose provider cost was not read, not tripped. Largest
call field **$0.5** (the unread-cost rule on the cut call). Cumulative
counter `cost_usd` **$0.5230112**. Cumulative `measured_usd` **$0.0230112**
(only costs the provider returned).

| Case | Result |
|---|---|
| W1 join and claim | **Yes.** One `opencode acp` child. The client connected the `hboard` MCP server and reported 12 tools, then called them. `tools/list` was not rejected. Join omitted `role`; the session row is role `builder`, model `grok-4.3`, family `xai`. `claim_next` leased the fixture step. Three `submit` calls with an empty commit returned `no_commit`. The step stayed `leased`. Eight proxy requests, measured **$0.02229935**. |
| W2 cancel during a stream | **Client stopped; upstream socket closed; no measured price for the cut call.** A second, separate `opencode acp` process was asked for an essay of more than 2000 words. After the first thought chunk, `session/cancel` was sent about four seconds later, while one proxy request was still in flight. The prompt ended `stopReason: cancelled`. Zero text chunks arrived after the cancel. The proxy wrote `CLIENT-DISCONNECT` and `cut=True`, and closed the upstream connection. No request was forwarded after that. `measured_usd` stayed **$0.0230112**. `cost_usd` rose by **$0.50** because the cut call returned no provider cost (`unknown_cost_calls` 1). |
| W3 missing variable | **Refused before launch.** `agent_token_env` named a variable that was unset. The runner printed `E-RUN-149: role builder agent_token_env HB_ABSENT_TOKEN is unset or empty` and journalled `E-RUN-149`. No `opencode acp` process was running. The proxy stayed at zero requests. |

## Daemon tool calls (W1)

The test daemon's log recorded:

| Tool | Result |
|---|---|
| `join` | ok |
| `claim_next` | ok |
| `submit` | `no_commit` |
| `submit` | `no_commit` |
| `submit` | `no_commit` |

`tools/list` is answered by the MCP process. The daemon log does not
contain that method. The agent log recorded `mcp connected` with 12
tools, and the later calls above succeeded. OpenCode `2.4.5` accepted
the list that carries `ttlMs` and `cacheScope` (DN-389). The phase 2
rejection did not recur.

The board event rows are `run_started`, `file`, `join`, `freeze`, and
`claim`. Refused submits are log lines, not event rows.

## Cancel, in the proxy's words

At the moment `session/cancel` was sent the counter had 10 requests, 10
forwarded, and 1 in flight. After the turn:

- requests stayed 10
- `cut_calls` became 1
- the new cost lines were one settled `POST /v1/chat/completions` at
  **$0.000712**, then `CLIENT-DISCONNECT`, then the same path with
  `cut=True`, status 200, and cost **$0.500000** (the unread-cost rule)
- `measured_usd` did not move on that cut line

The essay never reached 2000 words on the client. About 1313 characters
of chunks had arrived before the cancel, and none after.

This shows the ACP client stopped the turn and the proxy closed the
upstream connection. It does not show a provider invoice for tokens
generated after the close, because the provider did not return a cost
for that call.

W2 was not driven by the runner. The runner's prompt is fixed to the
join-and-work sentence, so a long essay cannot be requested there
without a product change. W2 used one short ACP session against the
same `opencode acp` binary and the same placeholder configuration.
W1 and W2 did not overlap. W3 launched no agent.

## Canary

The runner queue token and the enrolled builder token were counted, not
printed. Occurrences in the runner journal, the OpenCode log, the daemon
log, the proxy counter, the proxy cost log, and the worktree: **0** and
**0**. The MCP env directory was gone after the child stopped. The
temporary home, including the placeholder key file, was removed at the
end. The real provider credential was never read or written by this run.

## What stayed unverified

- Claude ACP and Codex ACP.
- Provider-console billing. The dollars above are the proxy counter.
- That the provider stopped generating before the socket closed. The
  evidence is the closed connection and the absence of a measured cost.
- A submit that advances the step. Empty commit was refused on purpose.
- Direct outbound blocking.
- That every grandchild of a later stop stays in the process group.
- Any model other than `grok-4.3` on this OpenCode build.

No workspace test suite, packaging, or production daemon was used.
