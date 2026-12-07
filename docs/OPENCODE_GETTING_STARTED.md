# Drive your first OpenCode session with HBoard

The runner starts an OpenCode session when the board offers work. OpenCode
uses its own HBoard MCP credential to join, claim and submit. Check both
systems: `ended done` describes a turn, not an accepted submission.

## Before you start

- Install `hboard` and its sibling `hboard-runner` from the same build.
  Prepare an owner-controlled loopback daemon, a disposable board project
  and workspace, and an enrolled role matching the workspace's
  `.hboard/roles.yaml`.
- Install the pinned OpenCode version with
  `npm install --prefix /opt/example-opencode opencode-ai@1.19.6`, using
  a writable prefix. Put its `node_modules/.bin` on the runner's `PATH`;
  `opencode --version` should report `1.19.6`. Do not start `opencode serve`
  yourself for this recipe. The runner starts its own authenticated server
  on `127.0.0.1` with an automatically selected port.
- Provision a read-only queue credential and a separate enrolled HBoard
  role credential. Supply them privately via `BOARD_QUEUE_TOKEN` and
  `BOARD_ROLE_TOKEN`, respectively. Keep the provider credential separate.
- Select the provider and model in the runner account's OpenCode profile,
  for example xAI `grok-4.3`. Use the provider's environment-variable
  mechanism (for example `XAI_API_KEY`); the child inherits the runner
  environment. Do not put keys in YAML, argv, shell history or the workspace.
  The runner supplies its own OpenCode config and disables project config,
  so do not rely on a workspace OpenCode config for model selection.
  Native key loading and model selection through this driven setup were
  not qualified; the paid trials used a loopback proxy.
- Set an enforcing provider-side spend cap before offering paid work.
  A start can make multiple provider calls. `daily_starts` counts runner
  attempts, `daily_tokens` counts observed usage, and `max_seconds` limits
  local turn time; none caps money or guarantees provider cancellation.
  The qualification run used an optional loopback counting
  proxy: only the proxy held the real key (`BOARD_XAI_API_KEY`), while
  OpenCode used a placeholder via `PL94_PLACEHOLDER_KEY`. The proxy reserved
  estimated spend before forwarding and bounded requests and output.
  Its fences were tested against mocks, not deliberately crossed upstream;
  reservations are not billed costs and the proxy is not a provider-side cap.

## Configure the runner

Save this example as `$HOME/.hboard/runner.yaml` outside the checkout.
Replace the fictional port, path, project, role, team, domains and model
family with the values enrolled for your fixture. `secret_env` names the
HBoard role credential, **not** the provider key. The adapter `url` is
an origin required by runner configuration, not the listening address
of a separately started OpenCode server. OpenCode's pin is built into
the runner. `billing` is a declaration, not provider configuration;
`model_family` is HBoard metadata. Put `domains` on the adapter as
shown, not on both the adapter and the role.

```yaml
queue:
  url: http://127.0.0.1:18080
  token_env: BOARD_QUEUE_TOKEN
adapters:
  local-opencode:
    kind: opencode
    url: http://127.0.0.1
    billing: api_key
    secret_env: BOARD_ROLE_TOKEN
    domains: [example-domain]
    max_seconds: 45
projects:
  scratch:
    example-role:
      adapter: local-opencode
      harness: opencode
      cwd: /work/example
      team: example-team
      model_family: xai
      acknowledged_untested: true
      limits:
        daily_starts: 3
        daily_tokens: 20000
        cooldown_seconds: 5
        consecutive_failures: 1
```

Keep the role acknowledgement: the runner still requires it. Give the
fixture the exact enrolled join metadata (including model and family)
and ask it to omit the optional record filter when claiming any eligible
step. Use a harmless step with a passing check and submit its actual
evidence. Follow the role's tool grants; the adapter generates the MCP
entry and permission policy.

## Check and run

1. With the queue empty, run `hboard-runner doctor`. Expected OpenCode
   lines on a fresh setup (the executable path is illustrative):

   ```text
   ok runner local-opencode OpenCode executable: /opt/example-opencode/node_modules/.bin/opencode
   ok runner local-opencode OpenCode version matches 1.19.6
   ok runner local-opencode scratch/example-role: OpenCode configuration valid
   info runner local-opencode scratch/example-role: OpenCode server absent
   ```

   Resolve failures and version warnings before offering work. Doctor
   checks local configuration, version and recorded server health;
   it does not start a server or verify model access or billing.
2. Offer one eligible step. Run `hboard runner` to inspect counts without
   launching anything, then `hboard runner run` in the foreground.
   Expect `started` and a fixed startup prompt. Confirm `join`,
   `claim_next` and `submit` on the board. An accepted submission in
   The supervised submission trial reached `verifying`; `ended done` also occurred without a claim.
3. If the session goes idle and work is still eligible, the runner can
   send a fixed re-prompt to the same session, subject to admission limits.
   With no further work, expect `OpenCode server idle stop` after the idle
   window (`HBOARD_OPENCODE_IDLE_SECONDS`, default 60). From another
   terminal using the same runner home, `hboard runner stop` publishes a
   marker; expect `stop requested` and runner exit. Inspect the board
   separately for work still leased before retiring the fixture.

### Recognize a guarded or recovered turn

| Observation | Meaning |
|---|---|
| `E-RUN-139` | The turn reached `max_seconds` (1–600, default 600). The runner requests abort and closes locally; an unconfirmed abort can trigger child shutdown. This does not release a board lease or prove provider cancellation. |
| `E-RUN-140` | Observed per-role tokens reached `limits.daily_tokens`. On an active turn the runner requests abort and closes locally; new starts are blocked until the next UTC day. The usage ledger survives restart, and reported usage can overshoot the cap. |
| Server exits while a step is leased | The status poll can relaunch the server and reattach to the stored session with the original deadline. The recovery trial observed the same lease owner and attempt and no prompt replay. Automatic continuation was not demonstrated. Check the original lease and session before intervening. |

## Manual `attach` fallback

Open OpenCode in the enrolled workspace and configure a local `hboard`
MCP entry that runs `hboard mcp` with the enrolled role environment
(`HBOARD_TOKEN`, `HBOARD_URL`, `HBOARD_PROJECT`), not the runner's queue
credential. Join and claim manually. In this mode the runner does not
supervise turns or apply its caps.

**Plugin recipe: non vérifié.** The
[adapter plan](plans/11-session-adapters.md#opencode-through-opencode-serve-read-and-tried-on-2026-12-04) records that
`session.idle` with `client.session.promptAsync` produced follow-up turns.
That is not an end-to-end test of the manual `attach` recipe: a plugin
that calls `peek_work` and re-prompts only when there is eligible HBoard
work was not verified. Until then, check for work and re-prompt manually.

## Qualification and references

The initial supervised trial observed idle re-prompt, marker stop,
idle shutdown and the daily start guard; the failure breaker was tested
only in a focused unit test. The follow-up trial
observed accepted submission, both active guards, admission blocking
after restart and reattachment without replay. The proxy also supplied
fixture instructions and tool-schema constraints. These runs do not
establish native billing provenance, provider-side cancellation, automatic
continuation after reattach, or end-to-end review and landing.

See the [recovery decision](DECISIONS.md#dn-341--a-status-poll-relaunches-an-opencode-server-that-died-mid-turn) and
[qualification decision](DECISIONS.md#dn-342--pl-94b-qualifies-a-proxied-opencode-submission-and-runner-guards), the [T3 owner guide](T3_GETTING_STARTED.md)
for the other driven adapter, the [runner errors](CONFIG_ERRORS.md) and
[known gaps](KNOWN_GAPS.md#opencode-turn-status-and-board-leases).
