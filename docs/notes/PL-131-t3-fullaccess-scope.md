# PL-131 — T3 full-access consent and local MCP staging

Static inspection, 2026-12-06, Board base `9fb0963`. Evidence is from the
installed desktop archive (`Contents/Resources/app.asar!/package.json:3–5`,
version `0.1.14-nightly.20261205.5748`) and public docs. The standalone
launcher resolves into excluded user state, so its target was not opened;
CLI syntax is from the same-version bundled CLI. No live validation.

Bundle references below are relative to `app.asar!/apps/server/dist/`.

## 1. Why consent failed

The rerun used a **plain, explicitly narrowed** pairing code, not the
CLI's default scope set. Full access requires all four scopes:
`orchestration:read`, `orchestration:operate`, `settings:write`, and
`source-control:write`. Both of the last two were missing from the
DN-284 recipe. The server checks every required scope before marking the
code consumed; the refusal is “That pairing code cannot grant this access.”
See `model-d9UKAKoz.mjs:4483–4489`, `relayTracing-Cv208xYo.mjs:1527–1558,
5820,6314–6321`, and the OAuth branch in `server-CSWy1EyQ.mjs:113234–113245`.

`t3 auth pairing create` mints a generic one-time code, not a mode-bound
MCP approval code. Repeat `--scope` to **replace** the defaults; omit it
for the 16 standard scopes, which already include all four. That default
also includes provider, maintenance, preview, diagnostics, terminal,
filesystem, access and relay permissions; it excludes `relay:configure`
and `review:write`. Options are `--scope`, `--ttl`, `--label`, `--base-url`,
`--json`, `--base-dir` and `--dev-url`. The ordinary TTL defaults to five
minutes; `--ttl` takes a duration (e.g. `5m`). There is no `--access`,
`--runtime-mode`, or `--interaction-mode` on this command. A plain code
sets the scope ceiling; consent selects **Read only** (read), a middle mode
(read/operate), or **Full access** (all four). A dedicated approval code
instead carries a mode-specific subject. An already authorized browser
can also approve if its session holds all required scopes.
`binCli-Dq-NJzK8.mjs:7462–7463,7502–7505,8917,8998–9022`
(“replaces the default set”); `model-d9UKAKoz.mjs:4351,4391–4409,4476–4510`;
`relayTracing-Cv208xYo.mjs:1533–1536,1880,1966–1972`;
[Outside agents](https://t3.codes/docs/outside-agents) and
[CLI](https://t3.codes/docs/cli).

Option A-widened, **reference only; not run**:

```sh
t3 auth pairing create --ttl 5m --label hboard-pl112-writer \
  --scope orchestration:read --scope orchestration:operate \
  --scope settings:write --scope source-control:write
```

Use the target host's matching `--base-dir` if it is nondefault. At OAuth
consent choose **Full access**, not Supervised. `default` is the MCP
writer's interaction mode, not a CLI flag or second consent choice.
The write guard checks “full-access” and “default” together; keep the
fixture thread supervised and the runner's scopes unchanged.
`server-CSWy1EyQ.mjs:16026–16074,16152–16155,101844–101846,105308`.

## 2. What the bearer can do

The MCP bearer receives exactly the selected access profile, not all the
scopes on the pairing code. For full access the four granted permissions are:

- `orchestration:read`: read environment projects, threads and activity.
- `orchestration:operate`: launch, message and stop threads, subject to
  server policy; a full-access ceiling can permit approval-skipping runs.
- `settings:write`: change settings, including MCP registrations; this
  does not fence writes to one server name or project.
- `source-control:write`: authorize source-control mutations on surfaces
  that accept the session and enforce this permission.

Tool guards and policy still apply. The session does not directly grant
terminal, filesystem, provider management, environment maintenance,
diagnostics, preview, review, access or relay scopes. That is not host
isolation: a full-access run or a configured stdio MCP process may itself
act on the host. Other privileged tools include environment preferences
and themes. Code TTL is not session TTL: the issued MCP session has a
30-day TTL unless revoked earlier. There is no MCP-write-only OAuth
profile; lowering the mode loses the writer gate. Local staging avoids
issuing a writer bearer.
`model-d9UKAKoz.mjs:4311–4352,4483–4489`;
`relayTracing-Cv208xYo.mjs:5628,6295–6310` (“bearer-access-token”);
`server-CSWy1EyQ.mjs:105063–105067,105113–105124,105363`.

## 3. Option B — add, verify, and remove one local project entry

1. In desktop **Settings → Projects**, identify the disposable PL-112
   project on the intended environment. In Settings, **Applying settings
   for …** should show the specific project, not **All environments**.
   The [project settings docs](https://t3.codes/docs/project-settings)
   describe the project selector, but neither they nor the pinned client
   bundle expose a verified project MCP definition editor. The **Sharing
   & access** MCP screen is for clients connecting *to* T3; do not pair
   there. The bundled CLI's `project` group only adds, removes or renames
   projects, not MCP entries (`binCli-Dq-NJzK8.mjs:10251–10255`; see
   [PL-129](PL-129-t3-mcp-registration.md) for the internal bridge).
2. In a terminal **on the environment host**, use its actual T3 state
   directory (`<base-dir>/userdata`, ordinary default shown below).
   Obtain the project ID from the matching title **and** workspace root;
   stop if the project is missing or ambiguous. Get the absolute private
   env-file path from the operator. `command -v hboard` should report the
   approved executable; if the T3 service cannot resolve `hboard`, use
   that executable's absolute path in the entry.

   ```sh
   state="${T3CODE_HOME:-$HOME/.t3}/userdata"  # override for the actual host service if different
   sqlite3 -readonly -header -column "$state/statev2.sqlite" \
     'SELECT project_id, title, workspace_root FROM projection_projects WHERE deleted_at IS NULL;'
   command -v hboard
   "${EDITOR:-vi}" "$state/settings.json"
   ```

3. Coordinate a quiet settings window (no parallel saves). In the editor,
   merge the member below into `projectSettingsOverrides[project-id].mcpServers`.
   Create missing maps but preserve existing keys. Use a fresh lowercase
   suffix; check the name is absent from both global and target project
   MCP maps. Do not put the member in top-level `mcpServers`, in the repo,
   or in provider settings. The command field is the executable; `mcp`
   is its first argument. Substitute the absolute env-file path as one
   JSON string (even if it contains spaces). No token, header or secret
   value goes in the entry.

   ```json
   {
     "hboard-pl112-<suffix>": {
       "enabled": true,
       "transport": {
         "type": "stdio",
         "command": "hboard",
         "args": ["mcp", "--env-file", "<absolute path supplied by operator>"],
         "env": []
       }
     }
   }
   ```

4. Save, then verify the exact member without dumping other settings.
   Replace the two placeholder shell values before running:

   ```sh
   project_id='<project ID>'
   name='hboard-pl112-<suffix>'
   jq -e --arg p "$project_id" --arg n "$name" \
     '.projectSettingsOverrides[$p].mcpServers[$n] // empty' "$state/settings.json"
   jq -e --arg n "$name" '(.mcpServers // {}) | has($n) | not' "$state/settings.json"
   ```

   Expect the enabled stdio definition with only the path and `true` for
   the global check. The service watches the file. Open the fixture only
   after staging; disk readback verifies configuration, not that Cursor
   loaded or called the tool. There is no expected registration dialog
   or consent screen. Provider delivery remains an authorized PL-112
   check in a fresh session; no prompt is needed for staging verification.
5. After the fixture session ends, reopen the same file and delete only
   that named project member. Repeat the checks: the first command now
   prints nothing and exits nonzero; the second still prints `true`.
   Do not restore an entire settings snapshot over unrelated edits.
   Retire the separate env file with the operator; removing a config
   member does not terminate an already-started process or revoke a
   credential. Check removal in a fresh session if doing runtime verification.

Evidence: `relayTracing-B6QcXcWh.mjs:4251–4255,6117–6126`;
`WorkflowStore-BItGkrt2.mjs:90700–90711,95287–95302,96089,96125`;
`model-d9UKAKoz.mjs:11719–11723,11739–11744,11765–11780`;
`runtimeLayer-CfjFVWNm.mjs:69288–69296`;
`server-CSWy1EyQ.mjs:105315–105322` (“With `projectId`, that project only”,
tool description at :105116).

## 4. Recommendation

Choose **B**: about five minutes for local setup/readback and two minutes
for removal; estimates exclude qualification. Only the environment's
`settings.json` changes for staging. The private shim file stays separate;
no writer client, code, bearer, auth records or paid prompt are needed.
Manual JSON editing can race with settings saves or select the wrong
project; the quiet window and exact readback address those risks.

A-widened is a fallback only with explicit owner authorization. Budget
about five minutes for issuance/consent and two for cleanup. It writes
pairing and session records in T3 state, puts a bearer in the OAuth
client's credential storage, and writes the same project member via
the settings service. Roll back by removing that member (`server: null`
with the same project ID and name), revoking the writer **session** in
**Settings → Sharing & access**, removing the client credential, and
revoking any unused code. Expiry or revocation of a pairing code is not
revocation of an issued bearer. If writer access is lost before cleanup,
use B to remove the entry. Neither route qualifies PL-112 or unblocks
PL-113 by itself.
