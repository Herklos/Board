# PL-110 — ACP study, phase 1

Base `121b337`. Stable ACP v1 protocol, JSON-RPC 2.0 over stdio, documentation
consulted on 2026-12-07: [transport](https://agentclientprotocol.com/protocol/v1/transports),
[initialization](https://agentclientprotocol.com/protocol/v1/initialization),
[sessions](https://agentclientprotocol.com/protocol/v1/session-setup),
[turn and cancellation](https://agentclientprotocol.com/protocol/v1/prompt-turn),
[permissions](https://agentclientprotocol.com/protocol/v1/tool-calls),
[files](https://agentclientprotocol.com/protocol/v1/file-system),
[terminals](https://agentclientprotocol.com/protocol/v1/terminals) and
[authentication](https://agentclientprotocol.com/protocol/v1/authentication).
Registry: [public snapshot](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json),
schema `1.0.0` on the same day. Agent versions are not the ACP version.

## Results

“Fake” demonstrates the fixture's behavior, not provider compliance.
“Spec” means reading only. The `probe` command below replays the
observations from the fake fixture.

| Q | Verdict | Evidence and limitations |
|---|---|---|
| 1 — Negotiation | YES | Fake: `probe` (`unsupported-version`, then v1). Offer 2 → response 1, local refusal if only 2 is supported; offer 1 → response 1. Spec: the agent chooses the offered version if supported, otherwise its latest supported version; the client does not proceed with an unknown version. |
| 2 — MCP stdio at session creation | YES | Fake: `probe`, assertion on `session/new`, response with an ID and invocation of a stand-in script. Spec: absolute `cwd`, `mcpServers` array. The stdio entry is below. The script does not speak MCP or launch `hboard`; end-to-end compatibility UNTESTED. |
| 3 — Turn and runner states | YES | Fake: `probe` observes `session/update`, `end_turn`, `cancelled`, and a JSON-RPC error. Proposed mapping, not integrated: prompt in progress → `Working`; pending decision → `WaitingForHuman`; back to `Working` after a response; `end_turn` → `Done` if the run criteria are met; unexpected error/EOF → `Failed`. `refusal`, `max_tokens`, `max_turn_requests`, and `cancelled` require an explicit policy; do not treat every successful RPC response as `Done`. |
| 4 — Refusal and waiting for a human | YES | Fake: `probe` selects the offered `reject_once` option. Spec: choose an offered `optionId`; `cancelled` is distinct from a refusal. The reverse request remains pending until answered; waiting for a human is a local state, not an ACP notification. Actual waiting and the behavior of an agent without a refusal option are UNTESTED; never select approval by default. |
| 5 — Cancellation | YES | Fake: `probe` sends `session/cancel` without an ID, resolves the pending permission as `cancelled`, then receives `stopReason: cancelled` on the original prompt. This does not prove that the process or billing stopped, or that effects already applied were undone. |
| 6 — Reload after process exit | YES | Fake: `probe` shuts down and reaps the first agent, then another process accepts `session/load` for the ID saved to disk. Spec: `loadSession` is optional, and loading replays history through updates; the fake agent does not replay history. Abrupt crashes, real persistence, and recovery of an interrupted turn are UNTESTED. |
| 7 — Are files and terminal required? | NO | Spec: omitted capabilities are unsupported (including `fs.readTextFile`, `fs.writeTextFile`, and `terminal`). Fake: `probe` works with `{}`; it does not test a disallowed reverse call. The minimal client must still handle notifications and permissions and respond properly to unknown calls. An absent capability does not block the agent's own tools. |
| 8 — Uniform env/browser authentication? | NO | Fake: `probe` reads `authMethods` and then sends `authenticate {methodId}` for a fake method. Spec: `agent` is the default method; other flows depend on the type and capabilities, including terminal if advertised. The protocol does not standardize a provider variable name or a universal browser login. Real variables and browser login are UNTESTED. |
| 9 — Billing per registry agent | UNTESTED | The registry command below checks the common schema: no billing field. The billing model for each entry remains unverified. OpenCode depends on the configured provider/model; for `claude-acp` and `codex-acp`, do not infer access, subscription, or cost from inclusion in the registry. Qualify separately by agent, account, and model. |
| 10 — Is a Rust crate available? | YES | Public metadata: [`agent-client-protocol` 5.6.1](https://docs.rs/crate/agent-client-protocol/5.6.1/source/Cargo.toml.orig), [license and footprint](https://lib.rs/crates/agent-client-protocol). Apache-2.0, release indexed on 2026-11-25 (a maintenance signal, not a guarantee). ~490 KB archive; lib.rs estimate for the amortized dependency graph ~11–20 MB (~3 MB compressed), not the HBoard delta or binary size. Graph branches: derive → proc-macro tooling, schema → serialization, Tokio/Tokio-util → runtime and utilities; derive and schema are already two new packages relative to the HBoard lockfile. Full transitive delta, effective MSRV, and compilation are UNTESTED. |
| 11 — Owned process shutdown | YES | Fake: `probe` (`shutdown`, `expiry`) closes stdin and waits for exit code 0, then exceeds 100 ms with another child and kills/reaps only its own `Popen` object (exit −9). No PID scanning or group signaling. Runner integration and real descendants are UNTESTED. |
| 12 — Replace all adapters now? | NO | The spec and `probe` support a common transport, not product parity. Test OpenCode first, then qualify `claude-acp` and `codex-acp` separately. Keep `attach`, native T3, and native OpenCode while the required features lack verified equivalents: attachment, native control, telemetry, persistence, permissions, and caps. |

Exact entry to pass in `session/new.params.mcpServers` (put the binary
on the controlled PATH or use its absolute path):

```json
{"name":"hboard","command":"hboard","args":["mcp","--env-file","/absolute/private/shim.env"],"env":[]}
```

The fixture checks the same array with a relative `fixture.env` for the shape
assertion only. No secret in `env` or in the arguments.

## Rust choices

For PL-45, start with the v1 stdio subset, with no new package, using
`serde_json` and the process primitives already available. Rough estimate,
not measured: 300–500 lines for the minimal typed transport (line limits,
IDs, reverse calls, EOF, timeouts), 400–800 lines for runner integration
(owned processes, permissions, states, logs), plus 300–600 lines of tests.
This does not include a terminal, an auth handler, or the full spec.
Revisit the SDK if the scope grows. Per [DEPENDENCIES](../DEPENDENCIES.md),
document any new selection and its dependency edges/features, compare it with the lockfile,
and do not introduce Tokio into `hboard-core`. Do not confuse reusing Tokio
with reusing the ACP crates or enable unstable features unless needed.

## Replay and scope

The Python script is kept outside the repository. Recreate a private directory and copy
the retained script into it; an empty HOME and launching without inherited environment variables
are important. The fixture uses pipes and no ports.

```sh
d=$(mktemp -d /private/tmp/pl110.XXXXXX)
chmod 700 "$d"
mkdir -m 700 "$d/home"
cp "$PROBE_SOURCE" "$d/probe.py"
(cd "$d" && env -i PATH="$PATH" HOME="$d/home" python3 "$d/probe.py")
```

Observed result: `PASS`, child processes 50246, 50247, 50248 (MCP script), 50249,
all exited. Public registry check, independent of the replay:

```sh
curl -fsSL https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json |
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["version"]); print(sorted(set().union(*(a.keys() for a in d["agents"])))); print([(a["id"],a["version"]) for a in d["agents"]])'
```

## Phase 2 — ran

The live run is [PL-110 phase 2](PL-110-phase2-real-agent.md). The commands
below remain the original replay contract; the run used the operator's
already-running counting proxy and the runner's ACP adapter.

## Phase 2 contract — not shipped as executables

Requires the owner's explicit approval and an owner-provided key. The
following commands are a replay contract, not executables shipped with
this study. Before running them, prepare and verify outside the repository `counting_proxy.py`
and `real_probe.py`, their interfaces below, the rate **and** an upper bound on
cost per request for the chosen model. Provide a test `hboard` and a private
`shim.env` file (0600) pointing only to a disposable daemon on a separate
port. Verify the OpenCode version, provider resolution, and that
the child's direct outbound network access is blocked; if any of these conditions
is unmet, do not launch. The key must be readable only by the proxy.

```sh
phase2=$(mktemp -d /private/tmp/pl110-real.XXXXXX)
chmod 700 "$phase2"
mkdir -m 700 "$phase2/home" "$phase2/project"
# Provision the approved fixtures, policy files, and temporary
# OpenCode configuration (proxy baseURL, fake agent-side key, single model).
cd "$phase2" || exit 1
env -i PATH="$PATH" HOME="$phase2/home" python3 counting_proxy.py \
  --listen 127.0.0.1:0 --endpoint-file "$phase2/proxy.url" \
  --policy "$phase2/approved-limits.json" --key-file "$OWNER_KEY_FILE" \
  --ledger "$phase2/ledger.jsonl" -- \
  python3 real_probe.py --cwd "$phase2/project" \
    --isolated-config "$phase2/opencode.json" --proxy-url-file "$phase2/proxy.url" \
    --mcp-env-file "$phase2/shim.env" --deadline-seconds 60 \
    --scenarios initialize,new,mcp,permission,cancel,reload,shutdown,expiry \
    -- opencode acp
python3 real_probe.py --verify-ledger "$phase2/ledger.jsonl" \
  --policy "$phase2/approved-limits.json"
```

The proxy must reserve the upper bound **before** forwarding each request, including
retries, and reject requests if the model, size, tokens, or maximum cost
are not bounded; a timeout or cancellation does not release the reservation
without proof. Test rejection first against a fake upstream, including two
concurrent requests and a limit overrun. No real agent, model, secret,
daemon, or paid call was used in phase 1.
