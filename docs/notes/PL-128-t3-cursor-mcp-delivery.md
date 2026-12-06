# PL-128 — T3 Cursor MCP delivery

Static inspection, 2026-12-06, HBoard base `53909a2`. T3 Code Nightly
`0.1.14-nightly.20261205.5748`, Cursor SDK `1.5.4` (both identified in
`Contents/Resources/app.asar!/package.json`). No live apps, pairing, credentials,
threads, or turns. No owner configuration inspected or changed.

## What the pinned driver does

Bundle locations below are relative to `Contents/Resources/app.asar!/`;
line numbers are from the extracted files.

| Layer | Evidence and consequence |
|---|---|
| Local agent | `apps/server/dist/server-CSWy1EyQ.mjs:40291–40318`: `dirs: [...input.runtimePolicy.workspace.extraRoots]`. `local.cwd` is the runtime cwd when non-null; `local.dirs` comes from extra workspace roots when workspace metadata is present. The worker calls `Agent.create`/`Agent.resume` with the effective options (`apps/server/dist/CursorAgentSdkWorkerProtocol-Crh8C-rw.mjs:446–462`). |
| Settings gate | Same server file, lines 40212–40218 and 40291–40316: `source !== "project"`. Sources are `project`, `user`, `team`, `mdm`, `plugins`, but `project` is included only with `full-access`, Auto Review off and sandbox off. T3 passes `sandboxOptions: { enabled: policy.sandboxEnabled }`. On macOS, the runner’s `approval-required` request defaults to Auto Review and sandbox on; even overriding one of those defaults alone would not satisfy the gate. |
| Inline MCP | Same server file, lines 40220–40237, 42033–42038 and 42190–42216: `mcpServers: turnMcpServers`. The create options do not inject HBoard. On send, T3 merges selected workspace entries with session tools (stdio command/args/env or HTTP URL/headers) and its own authenticated `t3-code` server; session entries win and blocked names are removed. The workspace helper reads from the Git root (cwd fallback), then user config, but only promotes selected stdio entries needing workspace-path expansion, respecting `mcp-disabled.json` (40060–40114). This is not a generic inline pass-through of `mcp.json`. The launch-to-thread mapping (105642–105670) does not forward an inline MCP field. The runner requests `approval-required` and an existing worktree; it does not supply an inline HBoard server (`crates/hboard/src/runner/t3/adapter.rs`). |
| SDK approval | `node_modules/@cursor/sdk/dist/esm/614.js:1`, local executor: `ignoreApprovals:!0`. That local SDK wiring enables project/user loaders by their respective setting sources; the file loader selects `isServerApproved:()=>Promise.resolve(!0)` when that option is true. This is separate from T3’s source gate, team policy, sandbox enforcement and approval of an individual tool call. |

This explains why project config can be visible somewhere in T3 or Cursor yet
not supply HBoard tools in the runner’s turn. It does not identify every
possible cause of DN-275: environment propagation, server startup, team policy
and tool execution were not observed.

## CLI reports vs. the pinned SDK

- **Project approval.** [Official MCP docs](https://cursor.com/docs/mcp)
  document the config locations; [ACP docs](https://prod.cursor.com/docs/cli/acp)
  describe approving servers interactively for ACP.
  [Multica’s public measurements](https://github.com/multica-ai/multica/pull/6776)
  on CLI `2026.07.20-8cc9c0b` report that running
  `cursor-agent mcp enable <server-name>` from the project root writes
  `~/.cursor/projects/<project-slug>/mcp-approvals.json`. The file is a JSON
  array of name-prefixed configuration hashes, not a copy of the entries or
  tokens. The pinned SDK contains an equivalent store format (same SDK file,
  `class rA`); the hash uses the path and serialized server config, so do not
  handcraft a record or assume it survives config/path changes. The command
  was not run and is not required by the inspected SDK path.
- **Noninteractive approval / sandbox.** A
  [September 2026 CLI report](https://forum.cursor.com/t/cursor-cli-can-see-my-mcp-servers-but-agent-sessions-still-cant-use-them/171696)
  confirms `--approve-mcps` as a session-only workaround; an
  [ACP integration report](https://github.com/openabdev/openab/commit/d461e4f1fa6df86537340c5aa09d4914cae68628)
  says it does not carry over to ACP. Neither is a T3 SDK launch option in
  the inspected path. There is no project pre-approval that restores a source
  T3 excluded. Do not equate server discovery, filesystem/process/network
  permission, and tool-call approval. Team allowlisting is documented but
  does not deliver configuration; an inline server can still be blocked
  ([SDK release notes](https://cursor.com/docs/release-notes/sdk)).
- **User scope (code and public docs only; no owner files).** The
  [official docs](https://cursor.com/docs/mcp) identify `~/.cursor/mcp.json` as
  user-wide. In the inspected driver/SDK path `user` remains selected and
  the SDK’s file loader skips the per-project approval check. This predicts
  eligibility without a project grant, not successful connection or execution.
  The forum also reports the global workaround for CLI, a separate surface.

## Options, from narrowest config footprint to widest

1. **Explicit per-turn delivery, keeping `approval-required` (recommended
   design).** Seek a supported T3 input that maps to the SDK inline server
   field, or request that T3 expose one. None was established for the pinned
   launch mapping. No project/user MCP file or approval write is needed.
   Undo by removing the turn-scoped server and revoking the HBoard credential.
   Do not send a literal secret in launch metadata: T3/SDK persistence and
   redaction are not qualified. Prefer a scoped process environment or a
   documented secret reference; no plaintext credential should be written
   to configuration.
2. **Disposable project entry (narrowest file-based scope).** Write only
   `.cursor/mcp.json` in the throwaway root, with the stdio shim and a
   `${env:HBOARD_TOKEN}` reference, not the value. Remove that entry with
   the worktree and revoke the credential. For a CLI-only comparison,
   the grant command above adds a separate user-state write; undo by removing
   only its approval record (or its new, dedicated approval file). It buys
   nothing for pinned T3 in `approval-required`. Project-file loading in
   pinned T3 would instead require `full-access`, no Auto Review and no
   sandbox; that changes enforcement for the whole turn and is not a
   like-for-like Phase A rerun. No approval file or policy change recommended.
3. **User entry (widest config scope).** If no supported scoped inline path
   exists, a separately authorized test in an isolated user profile can add
   only the HBoard entry to that profile’s `~/.cursor/mcp.json`, preserving
   `approval-required`. If isolation is unavailable, the owner’s global
   entry is a distinct, broader decision, not an automatic fallback. Remove
   only the added entry (or the file if created solely for the test), tear
   down isolated state, and revoke the credential. No literal token in the
   file: use the documented environment interpolation and verify that the
   already-running T3/worker actually receives the intended variable.

No option proves absence of credentials from logs, transcripts or runtime
state. Before qualification, confirm the shim receives the short-lived HBoard
credential (distinct from the T3 bearer), the actual agent can list and invoke
an expected HBoard tool, enforcement is unchanged, and cleanup revokes the
credential without leaving plaintext in inspected artifacts. A CLI listing
alone is insufficient. None of those checks ran in this spike.
