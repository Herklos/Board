# PL-129 — Project-scoped MCP registration in T3

Static inspection, 2026-12-06, Board base `fe5fca3`. Conclusion: **the pin has
a T3 project-scoped registration route that does not require editing Cursor
configuration or running the target thread in full access.** The MCP
registration caller and the target thread have different permissions.
This is a candidate for qualification, not evidence that HBoard ran.

Bundle references below are relative to `Contents/Resources/app.asar!/` in
T3 Nightly `0.1.14-nightly.20261205.5748`, with Cursor SDK `1.5.4`
(`package.json:3`, `node_modules/@cursor/sdk/package.json:3`). For readability,
S = `apps/server/dist/server-CSWy1EyQ.mjs`,
R = `apps/server/dist/runtimeLayer-CfjFVWNm.mjs`,
W = `apps/server/dist/WorkflowStore-BItGkrt2.mjs`,
M = `apps/server/dist/model-d9UKAKoz.mjs`.

## What goes into a Cursor turn

1. **Workspace entries:** S:40060–40114,42033–42038 reads the Git root
   (cwd fallback) and user Cursor files, selects stdio entries needing
   workspace expansion, and checks disabled names. `includeProject` uses
   the same gate as the native Cursor source (S:40212–40218): project is off
   in `approval-required`. Neither a conventional project MCP entry nor
   a Cursor approval record opens this path. See [PL-128](PL-128-t3-cursor-mcp-delivery.md).
2. **Session tools:** R:69255–69276,69739–69795 resolves materialized T3
   environment settings → project overrides → thread switches, drops
   disabled entries and expands environment references. R:69849–69902
   attaches the resulting tools to the provider MCP session, refreshing
   tools even when reusing the session credential. Preparation is called
   on attachment and session open (R:70602,71406); stage before opening
   the fixture rather than assuming a live edit takes effect immediately.
   S:40220–40239 maps the
   session tools to SDK stdio/HTTP entries and adds the built-in T3 server
   with its separate session credential. S:42190–42216 merges workspace
   first, session second, removes blocked names and sends `mcpServers`
   to Cursor. This merge does not require the Cursor `project` source.
   Provider policy, sandbox and tool-call approval can still affect use.

## Registration surfaces and authority

- **One project:** `t3_mcp_server_update` takes `projectId`, `name` and
  `server`; the environment validates the project and writes
  `projectSettingsOverrides[projectId].mcpServers[name]` through the server
  settings service (S:105113–105124,105235–105251,105302–105324;
  W:95286–95302,96118–96124). Omit `projectId` for a global entry; don't do
  that for this fixture. A complete project definition requires no global
  entry. An enable-only entry switches an inherited definition. Use a
  unique name: `server: null` removes the override and can reveal a
  same-name inherited server. The definition persists across turns and
  restart, is project-wide (including other threads/worktrees of that
  project), and has no turn TTL. Remove explicitly before project deletion;
  project deletion also calls override cleanup (W:110802 onward).
- **Writer versus target:** S:101757–101763,101843–101847,16026–16074,
  16152–16155 require orchestration capability, reject read-only/fenced
  callers, and enforce `full-access` **and** `default` for the MCP writer
  despite the tool description's wording. A thread caller also needs a
  live run or qualifying background subagent. An external caller is
  checked against its client ceiling instead. `orchestration:operate`
  alone under a supervised ceiling is insufficient (compare M:4484–4495,
  `apps/server/dist/relayTracing-Cv208xYo.mjs:6279`). Do not elevate the
  HBoard runner or target thread. Have the owner stage the project entry
  via authorized local T3 settings, or separately authorize a qualifying
  MCP writer. The settings schema and write path are verified; a dedicated
  desktop control for adding a project-only definition was not verified.
- **One thread:** `ThreadToolOverrides` is a boolean map, not a server
  definition (M:11795–11805,16961–16964). The thread action is persisted
  as `thread.tool-overrides-updated` (R:74873–74882,75190;
  W:83668 onward); reset the switch to inherit. For registration isolation
  use a project with only the intended thread. No inline registration
  parameter in `t3_thread_launch` (R:126733–126756, S:105642–105670).
- **CLI:** the installed launcher is a symlink into excluded T3 user
  state; its target was not opened. The bundled
  `apps/server/dist/binCli-Dq-NJzK8.mjs:8792–8800,10441–10465,10957–10975,13797–13798`
  shows a generic internal ACP MCP call and a launch wrapper, not a
  dedicated MCP registration command. The generic bridge is not a
  separate authority or per-launch field. No CLI was executed.

## Secret location and expansion

These are code-derived storage findings; no owner state was inspected.
Settings are written atomically to the T3 state directory's `settings.json`
(W:90710,95689 onward,96020–96043). Plain MCP string values are **not**
marked sensitive; raw arguments are also returned by the MCP read view
(S:105142–105158,105185–105233). A literal token is therefore unsuitable
in env, headers or argv. A `secretRef` is consumed into a sensitive setting,
stored as bytes in T3's `secrets/*.bin` through `ServerSecretStore`, with
redacted settings metadata and `{ stored }` in MCP readback
(W:90726,93409–93445,95062–95132,95855–96043). This is separate storage,
not evidence of encryption or universal redaction.

Resolved values enter the session and SDK send options in memory. The
worker's normal send log summarizes MCP names, not values
(`apps/server/dist/CursorAgentSdkWorkerProtocol-Crh8C-rw.mjs:294–309,493–507`);
the actual SDK receives the options (:542–554). The inspected config write
is a settings/secret-file path, not a thread event containing the definition.
Thread switch events carry names and booleans. No blanket absence from
tool-call inputs/results, persisted provider events, transcripts, SDK stores,
debug logs, or traces was established. A literal supplied in an agent tool
call can be exposed before masking the settings response. A file-path
argument avoids supplying the token to T3 at all, provided the shim reads
it directly and neither it nor its errors or tool results emit it. The
path remains visible and the file is still accessible to authorized local
processes; it is not a sandbox boundary.

For **T3-registered** stdio servers, the T3 server resolves `${VAR}` and
`${env:VAR}` in command, args and env values using server `Environment`,
then a login-shell lookup for unset names when available; missing required
variables omit the server (R:69324–69380,69739–69753). This is not the
runner's per-turn environment. The separate workspace expansion uses the
Cursor adapter's environment (S:40087–40102,42033–42038). An absolute
command and absolute credential-file argument avoid PATH, cwd and
interpolation dependencies; they are not the only viable route when the
server environment is controlled. Do not interpolate a token into argv.
Public references: [Cursor MCP configuration](https://cursor.com/docs/mcp),
[T3 Code](https://t3.codes/). The pin, not public CLI documentation,
establishes the T3 registration and resolution behavior above.

## HBoard shim and ranked next steps

`hboard mcp` is a unit command (`crates/hboard/src/cli.rs:121`) dispatched
directly to `run_shim` (`crates/hboard/src/main.rs:125`). The implementation
requires `HBOARD_TOKEN`, defaults `HBOARD_URL` to its loopback endpoint,
and optionally uses `HBOARD_PROJECT` for project selection
(`crates/hboard-mcp/src/shim.rs:283–291`). The existing `--env-file`
dispatch is for session launch (`main.rs:151–176`), not MCP.
`crates/hboard/src/session_cmd.rs:432–478` checks file `0600` and parent
`0700`, parses assignments and checks for a token; it does not check the
owner or validate the opened descriptor. The main binary's private
file creation (`main.rs:347,593`) does not change MCP input behavior.

Ranked by impact on the owner's existing configuration:

1. **Disposable T3 project, scoped stdio entry, private file.** The owner
   authorizes staging a project override and, separately, any later
   short-lived HBoard credential and paid qualification. Use an existing
   reviewed wrapper that reads a private env file and execs `hboard mcp`,
   if available. Otherwise propose `hboard mcp --env-file` as a small
   first-class change: keep default env-only behavior; open without
   following the final symlink, validate the opened regular file's
   owner/effective UID and exact `0600` mode in a private directory,
   parse (never source) only the three HBoard fields, and pass the
   resulting configuration into the shim without printing it or
   mutating the process environment. No implementation here. Only the
   project override in T3 settings and the external credential file are
   needed for delivery; no Cursor config write is required. Undo by
   removing the override, revoking the credential, deleting the file,
   and retiring the fixture. Normal SDK state writes during a live run
   are a separate question, not ruled out by this configuration route.
2. **Same project override, T3-managed secret or existing process env.**
   No shim change, but a sensitive reference puts bytes in T3's secret
   store and in the launch options at runtime. Environment interpolation
   avoids persisting the value in settings, but requires the server's
   environment to have it; changing a real server/login shell's environment
   widens the footprint. Both need owner approval for credential staging.
   Remove the entry and staged credential source and revoke the token.
3. **Isolated Cursor profile.** Writes user config only in the isolated
   profile, needs separately authorized Cursor credentials and teardown.
   Remove the profile and revoke the HBoard credential; do not assume the
   owner's existing login carries over (see [PL-119](PL-119-t3-code-3.md)).
4. **Real global settings or weaker enforcement.** A T3 environment-wide
   entry exposes the definition to other projects; a real Cursor user entry
   writes user-wide Cursor config. Either needs explicit owner authorization;
   remove only the added entry and revoke its credential. Project Cursor
   files plus a full-access target turn would additionally require dropping
   sandbox and Auto Review, so are not a like-for-like fallback. No real
   global setting, policy change or Cursor grant is recommended.

DN-275 remains the live baseline. DN-280's advice to keep runner enforcement
stands; the project override is the missing route to inline delivery.
Not verified: owner UI availability, authorization with a real client,
provider startup and filesystem access, actual tool list/invocation,
live artifact redaction, restart, and physical cleanup. This inspection
used bundle extraction and public pages only outside Board; no app or
CLI invocation, service connection, pairing, token, thread, turn, tests or
build.
