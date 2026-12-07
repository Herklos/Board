# Drive your first Cursor thread with T3 Code

HBoard's runner sees queue counts and starts a supervised T3 thread. Cursor
joins the board and does the work through a separate HBoard MCP connection.
A completed T3 thread does not prove that the board accepted its work.

## Before you start

- Install `hboard` and its sibling `hboard-runner` from the same build. Start
  an HBoard daemon you own and prepare a disposable board project, enrolled
  builder, and matching `.hboard/roles.yaml` in the workspace.
- On the runner host, use T3 Code build `0.1.14-nightly.20261205.5748`
  (MCP `2025-06-18`) with Cursor enabled and authenticated. Use a disposable
  T3 project pointing to the same workspace. T3 must be reachable at an
  explicit `http://127.0.0.1:<port>` origin, without a path or credentials.
- Keep three credentials separate: an owner-provisioned, read-only HBoard
  runner queue token for the board project and needed domains; the enrolled
  HBoard role token for Cursor; and a short-lived T3 pairing code. Normal
  enrollment cannot issue the reserved `runner` credential. If the owner
  has not provisioned one, stop before pairing; a builder token is not a
  substitute. Cursor billing
  is handled by T3's configured provider. Set an owner-approved budget
  before offering work.

## Configure the runner

On the board host, the owner can issue the read-only queue credential
with `hboard token create --role runner --machine <name>`. Add
`--project <project>` for a multi-project daemon and `--domain <name>`
for each required domain. The command writes the token once to stdout:
capture stdout privately (for example, redirect it into a new mode-600
file with `umask 077`). Do not echo it or paste it into the runner YAML.
Load the token as `BOARD_QUEUE_TOKEN` in the runner's private launch
environment; `token_env` below names that variable, not its value.

Save this as `$HOME/.hboard/runner.yaml` in the runner owner's home,
outside the repository. Replace the illustrative ports, workspace, project
ID and role details. The outer project key is the **HBoard** project;
`t3_target.project_id` is the **T3** project. The queue team and domains
must match the work you intend the role to see.

```yaml
queue:
  url: http://127.0.0.1:18080
  token_env: BOARD_QUEUE_TOKEN
adapters:
  t3-cursor:
    kind: t3
    url: http://127.0.0.1:18081
    billing: subscription
    version_pin: "0.1.14-nightly.20261205.5748"
    secret_env: BOARD_T3_PAIRING_CODE
    oauth_client_id_env: BOARD_T3_CLIENT_ID
    t3_target:
      project_id: "00000000-0000-4000-8000-000000000001"
      provider: cursor
      model: gpt-6.2-sol
      max_seconds: 45
projects:
  scratch:
    builder:
      adapter: t3-cursor
      harness: cursor
      cwd: /work/example
      team: delivery
      model_family: cursor
      domains: [code]
      acknowledged_untested: true
      limits:
        daily_starts: 1
        cooldown_seconds: 300
        consecutive_failures: 1
```

`billing` declares your actual provider arrangement (`subscription`,
`api_key`, or `local`); it does not configure or cap spend. The runner
still requires `acknowledged_untested` for T3. `max_seconds` belongs under
`t3_target` and accepts 1–600 seconds. `daily_starts` limits attempts per
UTC day. The target accepts no provider model options such as reasoning level.

Set `BOARD_QUEUE_TOKEN` and `BOARD_T3_CLIENT_ID` in the runner's private
environment. For reuse, the client must be registered for the exact
`<T3 origin>/oauth/callback` URI. If you have no compatible client and
authorize a new registration, omit `oauth_client_id_env`; the runner
then registers a public client during pairing. A configured client
rejected by T3 is not replaced automatically.

## Give Cursor project-local HBoard tools

Use the owner-only file (mode `0600`) created by `hboard enroll` for the
Cursor role. It contains shell-neutral `KEY=value` assignments and is
separate from the runner configuration and queue token. To load it into
an interactive shell, use the loader line enrollment prints for that shell;
do not source the file directly. The shim can read it directly with
`--env-file`, as shown below.

For a manual project-local registration, identify the project by title **and** workspace root on the environment
host, coordinate a quiet settings window, and merge one fresh member into
`projectSettingsOverrides[project-id].mcpServers` in that host's
`userdata/settings.json`. Do not add a global entry or overwrite other
settings. Use an absolute executable path if the service cannot resolve
`hboard`. The member looks like this:

```json
{
  "hboard-scratch-example": {
    "enabled": true,
    "transport": {
      "type": "stdio",
      "command": "hboard",
      "args": ["mcp", "--env-file", "/private/example/role.env"],
      "env": []
    }
  }
}
```

Do not pass an inherited `HBOARD_TOKEN` to the shim when using `--env-file`.
Read back the exact member and verify the name is absent from the global
map. Use a fresh thread: disk readback alone does not prove
Cursor discovered the tools. Manual registration needs no writer pairing. The qualification run
verified live delivery using the same project-local entry shape staged
through a writer session, not a separate live run of the manual edit route.

Use the writer interface only if explicitly authorized: a separate short-lived code with
`orchestration:read`, `orchestration:operate`, `settings:write`, and
`source-control:write`, selecting **Full access** at consent. Add/read back
only the named project member, revoke the writer session, and use
`server: null` for that same project and name when removing through the
writer interface. If writer access is gone, remove it via the manual project-local edit. Never
use a full-access writer session as the runner credential.

## Pair, check, and run

1. With the queue still empty, mint a fresh, narrow T3 pairing code for
   the runner. On the intended T3 host, use the matching service base
   directory and origin if nondefault:

   ```sh
   t3 auth pairing create --ttl 5m --label hboard-runner-example \
     --scope orchestration:read --scope orchestration:operate
   ```

   Set `BOARD_T3_PAIRING_CODE` privately. The runner exchanges the code
   for approval-required access. Do not put its value in YAML, argv,
   shell history, or Cursor's MCP environment.
2. Run `hboard-runner doctor`. Fix failures before proceeding. The T3
   check validates local configuration and credential presence; it does
   not pair or verify the remote build, authentication, or scopes.
   `E-RUN-135` is the expected warning about those unverified checks.
3. Offer one harmless, claimable builder step in the configured team and
   domain. Have the fixture ask for a small report and submission via
   HBoard, with no external action. Run `hboard runner` without a
   subcommand to check for a count of one without launching anything.
   Start `hboard runner run` in the foreground and watch the T3 project for
   one new supervised Cursor thread. The runner sends its fixed role
   startup text; it does not send the fixture as a launch prompt.
4. Verify on HBoard that the agent called `join`, `claim_next`, and
   `submit`, and check the resulting step state and any human gate.
   Independently read the T3 thread state. If no claim arrives, check
   project-local MCP discovery, the role credential, and queue eligibility
   before allowing another attempt. Do not treat `ended done` as proof
   of submission.
5. Shut down the runner gracefully (Ctrl-C in the foreground). Look for
   `T3 OAuth revocation confirmed`: the runner requires successful
   revocation and one same-bearer MCP probe returning `401`. On
   `E-RUN-136`, missing confirmation, or forced termination, revoke the
   exact run-created session in T3 **Settings → Sharing & access** and
   verify it is absent from the session list. Revoke any unused pairing
   code separately. Code expiry does not revoke a bearer; session
   revocation does not delete the public client registration.
6. Remove only the named project MCP member and repeat route B readback.
   Retire the private env file and fixture credential. Removing the
   entry does not revoke a credential or stop a running MCP process.
   Review any pending or leased work before retiring the fixture.

## Interpret runner diagnostics

| Code | Meaning or next check |
|---|---|
| `E-RUN-004`, `E-RUN-011`, `E-RUN-023` | Check environment variable **names**, the queue credential/configuration, and the explicit adapter acknowledgement, respectively. |
| `E-RUN-126`–`E-RUN-129` | Check OAuth/transport, build pin, MCP protocol, or T3 control rejection, respectively. |
| `E-RUN-130`, `E-RUN-132` | Lost MCP session or unusable thread reference/observation. Inspect the host before retrying; neither confirms termination. |
| `E-RUN-131`, `E-RUN-134`, `E-RUN-135` | Check the target, role harness and loopback origin; check pairing/client environment; or note doctor's unverified remote checks, respectively. |
| `E-RUN-133`, `E-RUN-137` | Explicit stop is unsupported; at the duration limit the runner requests interrupt and closes locally. Check host state separately. |
| `E-RUN-136`, `E-RUN-138` | Revocation not confirmed; or configured OAuth client rejected. Inspect sessions or check the exact redirect URI and pairing credential, respectively. |

See [the runner error reference](CONFIG_ERRORS.md) for individual codes.

## What the qualification covers

- Phase A confirmed live Cursor MCP join, claim and submit, board-level
  approval requests, re-offer on a **new** thread, and bearer cleanup.
  HBoard approval is not T3 runtime approval; handling a pending T3
  approval was not verified. Same-thread idle re-prompt is unsupported.
- Phase B observed a roughly nine-second T3 restart with no active thread.
  Stored threads and settings were unchanged; the desktop session was
  replaced and the other observed sessions were unchanged. Restart
  during an active turn was not tested. Separately, an HBoard daemon
  restart moved a leased step to `needs_check` for the owner; a new
  agent could not reclaim it.
- Phase C observed the runner's `E-RUN-137` and T3's `interrupted` state
  after a single interrupt request. It did not establish that the model
  stopped acting. Cursor token counts and spend were not observable;
  start and duration limits are not usage or spend caps. Three inert
  public client registrations remained after qualification; their
  deletion was not verified.

See the [T3 qualification decision](DECISIONS.md#dn-340--publish-the-t3-owner-guide-with-qualification-limits-pl-113),
[session adapter plan](plans/11-session-adapters.md),
[task tracker](plans/06-tasks.md), and [decision log](DECISIONS.md).
