## DN-409 — A template idempotency key does not cross requests

An activate or deactivate result is replayed only for the same key, route,
template, project, and body. Preview stores nothing. A different route,
template, project, or body is `idempotency_conflict` and writes nothing.
A response that fails validation, including `422`, is not stored, so the
same key can still submit a corrected body. A key of 128 bytes is accepted.
A missing, blank, or longer key is `bad_idempotency_key`.

## DN-408 — A playable workflow already on disk stays playable

A new domain names a playable workflow whose file is already on the board
when that file's `name` is the workflow id. The file is kept. The preview
lists it in `workflows_playable`, not in `workflows_not_playable` with an
empty `missing` list. A file that defines a different name is not adopted.
An existing domain workflow list is not extended with a file already on
disk. Family independence is not decided at preview time. `reason` may be
`independence_same_family` or `independence_unassigned` on a not-playable
entry; this API does not emit it.

## DN-406 — Domain templates are activated through the local owner API

`GET /v1/domain-templates` is readable by any owner session. Preview, activate, and deactivate use the same local-owner gate as `PATCH /v1/settings/address`. Activation and deactivation answer `restart_required` because the running daemon keeps the configuration it loaded. The template module remains the only writer of a project's config directory.

## DN-405 — A role submit normalizes evidence keys before the tag check

`submit` removes control characters from the evidence text, parses the
result as JSON, then strips control characters from object keys and
refuses a `tags` field. Two keys that strip to the same name are
refused as well. That check runs before a stored result is
returned, so a retry that adds `tags` is refused. A literal byte between
`ta` and `gs`, or a JSON escape such as `\u0000`, cannot spell `tags`.
Evidence that is not JSON after that pass is unchanged. The workflow
guards still see the sanitized evidence text.

## DN-404 — A skipped claim does not keep a resource lease

`claim_next` may acquire a step's resources before it discovers that the
candidate is the same model family as the builder. That candidate is not
leased. The resource rows acquired for it are deleted before the call
returns `same_family` or moves on to another candidate.

## DN-403 — An idempotency key is bound to one create shape

A stored create result is replayed only for the same shape and the same
content. Shape is a single record, or a create that uses `links[].new`.
The fingerprint is stored on the result, including a plain create of a
non-task record. It covers the title and criterion as received, the
predecessor list, and any fields or links the request carried even when
that path does not apply them. The comparison runs before the current
size limits. It applies only to a key supplied by a client. Internal
keys such as `decompose:` and `grouped:` keep reusing the stored row.
A result written without a fingerprint, including a database written by
0.1.0 or 0.2.0, still replays. Any other reuse of a client key is
`idempotency_conflict`, and no further record is written.

## DN-402 — A related link is one edge, published or pending

`related_to` is stored in one direction. Proposing the other direction is
`duplicate_link` when either record already has the edge in its published
revision, its stored links, or a proposal that is still open. Approval
checks the same set. A pending proposal that removes the published edge
does not hide it.

## DN-358 — Publish the OpenCode owner guide with qualification limits (PL-95)

Use the [OpenCode owner guide](OPENCODE_GETTING_STARTED.md) for a first
driven session. Separate the queue, MCP role and provider credentials.
Require an enforcing provider-side cap for paid work: runner limits are
not spend limits, and the PL-94 proxy is an optional additional fence.
Use PL-94 and PL-94b as evidence for the observed lifecycle, without
claiming provider-side cancellation or automatic continuation after
reattachment. The queue-aware `session.idle` attach plugin is unverified.

## DN-342 — PL-94b qualifies a proxied OpenCode submission and runner guards

The [paid trial](notes/PL-94b-opencode-real.md) submitted passing local
evidence and advanced to `verifying`. The runner's `ended done` label
also occurred without a claim and therefore remains turn-level.
Live duration and token guards produced `E-RUN-139` and `E-RUN-140`.
The duration path closed the child when abort was not acknowledged;
the token counter blocked admission after runner restart. A verified
OpenCode child killed during an active lease was relaunched and the
runner reattached without replaying the prompt or transferring the
lease. These are isolated observations through a fixture proxy, not
proof of provider-side termination or native billing provenance.

## DN-341 — A status poll relaunches an OpenCode server that died mid-turn

PL-133 had dropped the server liveness check from `status`, so a server that
exited during a turn produced a launch failure instead of the relaunch and
session reconciliation that existed before. The check is restored before the
guards read the server, and `status_relaunches_a_server_that_died_mid_turn`
fails without it. The guards (DN-331, DN-332) apply to the relaunched server
with the same deadline.

## DN-333 — Turn status does not establish a board lease outcome

The runner has the adapter session and a role-level queue offer, not the
agent's item lease or submission result. Keep `ended done` as a turn-level
label until the runner has authoritative lease information without another
network call. See [known gaps](KNOWN_GAPS.md#opencode-turn-status-and-board-leases).

## DN-332 — OpenCode admission budgets reported tokens, not money

`limits.daily_tokens` is optional and per role. At or above the cap, defer
the start without consuming a start attempt or tripping the consecutive
failure breaker. On an active turn, request abort and close with `E-RUN-140`.
Persist observed usage increments in a private ledger alongside adapter
state. The UTC observation day resets the total, while per-message
high-water marks prevent recounting a reused session or a restarted runner.
Use reported input, output, reasoning and cache tokens; prefer cumulative
step usage when present. Reported monetary cost is a diagnostic only.

## DN-331 — OpenCode active turns have an independent deadline

`adapters.<name>.max_seconds` accepts 1–600 seconds for OpenCode and defaults
to 600. The deadline covers prompt delivery and active observation, including
human waits, but excludes cold server startup. Recovered turns use the
durable start time when available. At the deadline the runner issues a bounded
abort request and records `E-RUN-139` locally. This does not establish that the
provider has stopped acting or that a board lease has been released.

## DN-340 — Publish the T3 owner guide with qualification limits (PL-113)

Use the [T3 owner guide](T3_GETTING_STARTED.md) for a first supervised Cursor
thread. Keep queue admission, role MCP access, and T3 pairing separate.
Prefer project-local route B for owner staging without a writer bearer;
[PL-112](notes/PL-112-t3-run.md) verified live delivery with the same entry
shape via the writer path, not a separate live manual-edit run. A runner
timeout is a local close and interrupt request, not proof of model stop.
Active-thread restart and T3-side approval handling remain unverified;
daemon-restart lease review stays with the owner.

## DN-314 — PL-112 verifies the runner duration limit against the host

At `max_seconds` the runner requests one interrupt and ends the session
with `E-RUN-137`; the host independently reported the thread `interrupted`
at the same moment and kept it so for three minutes. This verifies the
limit and the host-side interruption state. It does not show that the model
stopped acting, and the host later touched the thread record once without
changing its status. Treat `interrupted` as the host's state after a request.

## DN-313 — A leased step becomes `needs_check` when the daemon restarts

A daemon started on a database holding an unexpired lease moves that step to
`needs_check`, and `claim_next` does not return it. A runner or agent cannot
resume such a step by claiming; the owner must resolve it. A restart of the
T3 host with no active thread left threads, sessions and settings unchanged
(about nine seconds of downtime). Restart with an active thread remains untested.

## DN-312 — PL-112 verifies queue re-offer separately from interruption

The same live runner connection served the same role queue a second
time after cooldown, launching a distinct approval-required Cursor
thread against a second fixture. HBoard recorded pending approvals;
T3 reported no pending runtime requests. Both turns completed before
the 45-second bound. This verifies re-offer and natural completion,
not the remote interruption outcome or reassignment of the first
fixture. Do not retry either paid turn to fill that evidence gap.

## DN-311 — PL-112 live reuse requires a runner-compatible OAuth client

The real runner refused the existing writer client with `E-RUN-138`
against an empty queue, without registering or starting a thread. The
unused pairing code was revoked; session IDs were unchanged. One new
public client registered with the runner callback then supported both
the four-scope writer and a separate approval-required runner session.
Use callback compatibility as a precondition for sharing a public
client ID. Do not share the bearer, or count session revocation as
public client deletion.

## DN-330 — PL-94 verifies paid runner join and claim, not completion

The real OpenCode runner joined and claimed on a disposable board.
An OpenCode turn ending does not establish that HBoard accepted its
submission: the synthetic submit returned `tests_not_passing` and the
lease remained active. Recovery of an active lease and active-turn
duration enforcement remain unverified. Keep unattended paid OpenCode
behind PL-133; runner start limits do not bound model requests. The
[PL-94 report](notes/PL-94-opencode-real.md) records the isolated proxy
limits, per-request ledger, and remaining gaps.

## DN-310 — PL-89 verifies OpenCode behavior through a counting proxy

The runner limits starts, not individual model responses. The isolated
probe used an off-repository proxy that stopped after six upstream
requests; the seventh received local HTTP 429. OpenCode 1.19.6 exposed
`model.providerID` after prompting, and the real model exercised
permission denial, pending rejection and idle re-prompt. This verifies
classic OpenCode HTTP behavior with a proxied model, not native billing
provenance, cancellation or HBoard lease handling.

## DN-289 — Reuse an existing OAuth client for runner pairing

An adapter instance may name an environment variable with
`oauth_client_id_env`. The runner reads the existing public client ID
from that variable and uses it for the same PKCE S256 flow without
registering a client. A rejected request does not trigger registration.
Omitting the option preserves dynamic registration. The runner does
not persist the ID across runs. Live qualification remains open.

## DN-296 — PL-112 verified supervised Cursor delivery on one live turn

The project-scoped override delivered HBoard tools in the supervised
Cursor session. A real accepted builder step verifies join, claim and
submit. Both writer bearers and the runner bearer were refused after
revocation; the original writer client also served the removal. The
final writer readback found no project entry.

Do not treat the runner's `E-RUN-137` as remote stop evidence. The
one-start fixture did not establish re-offer or capture independent T3
thread state. Preserve these as separate qualification checks. A
follow-up within the two-client budget should collect evidence and
re-offer while the same runner connection is still open.

## DN-295 — PL-112 rerun 7 stopped at project authorization preflight

The two residual public OAuth clients are now permitted, but the
disposable project must exist before either writer or runner pairing.
The installed project CLI and host project tool use existing host
authorization and expose no fixture credential parameter. The operator
expressly ruled out ambient rights and reserved writer bearers for the
MCP entry alone. Stop before project creation. Resumption requires
authorization for scoped host project lifecycle operations or a
disposable project provisioned separately.

## DN-288 — PL-112 rerun 6 stopped at runner client preflight

The pinned runner registers a separate OAuth client when pairing for
approval-required access. It cannot reuse the writer's client. Writer
reuse across add and remove therefore still leaves two public clients,
and DN-287 found no supported deletion. The approved exception for a
second writer client applies only to removal. No live staging was done.

## DN-287 — PL-112 widened A stopped before OAuth registration

The owner authorized two project-local writes using separate full-access
sessions, with client deletion after each write. No supported client
deletion route was verified on the live CLI build. Do not equate revoking
a session or verifying its `401` with deleting its OAuth client. No live
write or paid turn took place; PL-112 and PL-113 remain open.

# DECISIONS

Choices made where the spec was silent:

1. **Timestamps without chrono**: hand-rolled civil-date conversion for ISO 8601 strings to avoid an extra dependency. Only second precision is used.
2. **No ORM / no transactions trait method**: the `Store` trait is dyn-compatible (no generics); each engine move is a sequence of store calls. SQLite is still the single writer.
3. **`hboard grants` output**: claude-code emits JSON, codex emits TOML; `--out <path>` writes a file, otherwise stdout. Everything (tool mapping, worktree glob, check command) is derived from `.hboard/roles.yaml` — mapping documented in `crates/hboard/src/main.rs` (`board_tools_for`).
4. **Scheduled runs**: a due schedule enqueues a synthetic run; next fire time is computed by a hand-written five-field cron parser (`cron_next`), not a flat 24h and not croner (croner 5.x requires chrono). `catch_up: skip` does not replay missed fires.
5. **UI login**: GET/POST `/login` compares the secret in constant time and sets an HttpOnly, SameSite=Strict cookie; `/logout` clears it. CSP is `default-src 'none'; style-src 'self'; form-action 'self'`.

## Later decisions

- **Hand-written stdio shim instead of rmcp** (F1.4): the owner prefers few dependencies; the shim was verified against the MCP 2024-11-05 spec (no reply to notifications, ping answered, -32601/-32700 error codes, clean EOF exit) rather than pulling the SDK. Revisit if the spec grows.
- **Hand-written cron parser instead of croner** (F2.3): croner 5.x depends on chrono; a small parser keeps the dependency list flat. Supports `*`, lists, ranges, steps, MON/JAN names.
- **Grants from config** (F2.7): role tools map to board tools via one documented function (`write`→submit, `test`→verify, neither→neither); worktree glob and check command are config fields, not literals.

## Deviations from the original prompt / plan (logged at F0)

- **Pushed to `main`, not `master`**: the repo's default branch is `main`; the prompt said master. Kept `main`, reported here.
- **Built M5 and M6 although out of scope**: they are labelled experimental in docs/CONFORMANCE.md and not extended further.
- **Hand-written stdio shim instead of rmcp**: kept after F1.4 spec check; see Later decisions.
- **Cron**: real parser since F2.3; see Later decisions.
- **UI login page**: added in F1.3; item 5 above describes current behaviour.

## Documentation check (F2.8, read 2026-11-30)

Read live on 2026-11-30:
- Claude Code permissions: Anthropic docs + guides confirm `permissions.allow`/`ask`/`deny`
  lists with `Tool(pattern)` syntax (e.g. `Edit(src/**)`, `Bash(npm run test:*)`),
  evaluated deny → ask → allow, first match wins. Generated claude-code files match
  this shape: `Edit(<worktree_glob>)` in allow for writers, bare `Edit` in deny for
  non-writers, `Bash(<check>)` scoped only, `mcp__hboard__<tool>` entries in allow.
  No difference found. (Sources: docs.anthropic.com Claude Code settings/permissions
  reference; agentscamp.com and claudefolio.com permission-syntax guides.)
- Codex CLI: openai/codex's config reference (config.md in that repo); MCP servers are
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

## F2.11 shim protocol (official spec, read 2026-11-30)

Pages read on modelcontextprotocol.io on 2026-11-30:
- /docs/2026-07-28/learn/versioning (current revision is 2026-07-28)
- /specification/2026-07-28/basic/versioning (per-request _meta versioning,
  UnsupportedProtocolVersionError code -32022 with data.supported)
- /specification/2026-07-28/server/discover (mandatory server/discover RPC)
- /specification/2026-07-28/basic/transports/stdio (discover as stdio
  backward-compatibility probe)

Decisions: the shim supports 2026-07-28, 2025-11-25, 2025-06-18, 2025-03-26
and 2024-11-05 (listed in SUPPORTED_VERSIONS). Legacy initialize answers with
the client's version if supported, else the newest supported. Modern requests
carrying an unsupported _meta version get -32022. server/discover is
implemented. The 2026-07-28 stateless flow needs no session state on our side
beyond what we have; no initialize handshake is required for modern clients,
so none is enforced.

## F2.12 _meta position (official schema, read 2026-11-30)

Pages read on modelcontextprotocol.io on 2026-11-30:
- /specification/2026-07-28/schema.md — `RequestParams` carries `_meta`, so the
  protocol version, clientCapabilities and clientInfo are read from `params._meta`,
  never from the top level. `Result` requires `resultType` under 2026-07-28
  (absent means "complete" for older revisions); `ResultMetaObject` may carry
  `io.modelcontextprotocol/serverInfo`.
- /specification/2026-07-28/basic/index.md — every request supplies metadata in its
  `_meta` field; stdio is stateless per request.

Fix: shim reads version/caps/info from params._meta only; modern results for
tools/list and tools/call carry resultType "complete" and _meta serverInfo.

## Workspace split (prompt 2, phase W, 2026-11-30)

- **Question**: one crate or a workspace? **Choice**: four crates — `hboard` (binary), `hboard-core` (engine/types/Store trait, no tokio/axum/reqwest/rusqlite), `hboard-sqlite` (only rusqlite user), `hboard-mcp` (shim, no other HBoard crate). **Reason**: compiler-enforced layering matching the ground rules; verified with `cargo tree`.
- **StoreError::Sql(rusqlite::Error) became StoreError::Backend(String)** so core stays rusqlite-free; the orphan rule prevents a From impl in the adapter crate.
- **Store conformance suite** lives in `hboard_core::testing` behind the `testing` feature; every adapter must pass it unchanged.

## Field-run preparation (prompt 2, phase R, 2026-11-30)

- **HBOARD_TRACE**: shim appends one metadata-only JSON line per message (timestamp, direction, kind, method, id kind, protocol version, _meta key names, error code). Never params values, arguments, results, headers or the token; file mode 0600. Off by default.
- **Dogfooding files** at repo root `.hboard/` are Proposed; the owner may delete them. Check command adapted to `cargo test --workspace`. No task filed.

## W9 shared tool table (2026-11-30)

- **Question**: the shim's tools/list was a static list of 9 tools and had drifted from the grants (add_fact missing). **Choice**: one table `hboard_core::tools::TOOLS` (name, gate, description) is the single source for both `tools/list` (`board_tool_definitions`) and the generated grant files (`board_tools_for`). **Reason**: the two can no longer drift; test w9_tools fails on any divergence. The shim lists all tools and does no per-role filtering.
- **Rule change**: hboard-mcp now depends on hboard-core, overriding the W-phase rule "hboard-mcp depends on no other HBoard crate". hboard-core has no tokio/axum/reqwest/rusqlite, so `cargo tree -p hboard-mcp` still shows neither axum nor rusqlite. Landing tools (M4) are listed but granted to no role, keeping golden grant files byte-identical.

## W10 tool table location (2026-11-30)

- **Question**: W9 put the shared TOOLS table in hboard-core, making hboard-mcp depend on it. **Choice**: the table (name, gate, description, experimental flag, order) now lives in hboard-mcp (`hboard_mcp::tools::TOOLS`); hboard-mcp depends on no other HBoard crate again, and the hboard crate imports the table while keeping the role-gate mapping (`hboard::board_tools_for`). **Reason**: restores the W dependency rule; `cargo tree -p hboard-mcp` shows no hboard-core/axum/rusqlite.
- **Experimental tools**: landing_acquire/landing_record are marked `experimental: true` and tools/list omits them unless HBOARD_EXPERIMENTAL=1. They are still granted to no role, so golden files are unchanged.

## C1 schema migrations (2026-11-30)

- **Question**: how to version the SQLite schema. **Choice**: `schema_migrations(version, name, applied_at)` in hboard-sqlite with an ordered `MIGRATIONS` constant; each migration runs in its own transaction and is recorded in the same transaction; a legacy DB (v1 tables, no migrations table) is verified table-by-table then stamped v1; a DB newer than the binary is refused with database_newer_than_binary; a non-empty DB is copied to `<db>.pre-v<N>.bak` before a migration. **Reason**: C1 of prompt 3; migrations belong to the adapter, not hboard-core.

## C2 atomic moves (2026-11-30)

- **Question**: how to make every engine move atomic while keeping `Arc<dyn Store>` object-safe. **Choice**: `Store::transact(&self, f: &mut dyn FnMut(&dyn Store) -> Result<Value, Value>)` — non-generic, so object-safe; the closure gets a transaction-bound view, commits on Ok, rolls back on Err and on panic (catch_unwind + ROLLBACK), nested calls fail with `nested_transaction`. SQLite holds the connection mutex for the whole closure and runs BEGIN IMMEDIATE; the view forwards to free functions on the live connection. Engine errors cross the boundary as JSON (`StoreError::Closure`). Every mutating Engine method (17 + tick per item) runs in one transaction; the FailingStore test proves a failed call leaves the store byte-identical and the key is not consumed.

## C3 config-driven daemon (2026-11-30)

- **D1**: config is loaded once at daemon start from `<repo_path>/.hboard/` (optional `config_dir` override in the project entry); any parse/validation problem prints every `file:line: message` and exits 2 before binding (`hboard daemon --check` does the same and exits 0 with `ok`). A config change takes effect after a restart.
- **build_engine** (hboard crate) fills EngineConfig from roles.yaml: families in file order (defaults only when the file has none), independent_roles from every role with independent_of, role_tools from board_tools_for for every role. `run_daemon` no longer uses EngineConfig::default; the Default impl stays for unit tests.

## C4 runs pinned to workflow snapshots (2026-11-30)

- **D2**: every run stores a canonical-JSON snapshot of the workflow file plus its SHA-256 (`runs.yaml_snapshot`, `runs.yaml_hash`); migration 2 adds `steps.name`. **Reason**: the engine must run what the YAML said at run start, not what it says now.
- **D3**: `Engine::start_run(record, workflow, key)` creates the run and step 0 from the flow's first entry (role from the entry name, max_attempts from max_loops, team from teams.yaml) in one transaction; `file_record` routes through it, choosing the workflow when `into` is empty (ambiguous_workflow when zero or several created-trigger workflows match the source team and kind).
- **Schedules**: `ensure_schedules` runs at daemon start and creates one `schedules` row per `schedule: <cron>` workflow (idempotent by id, far-future bound on list_due_schedules lists all). A due schedule in `tick` starts a run on the most recently updated open record of the workflow's kind, or logs `schedule_skipped` when none exists; the fire event key is `sched:<id>:<now>` and the run event key is `<key>:run` so a replay cannot collide.

## C5 guards, verification stage, loops (2026-11-30)

- **D4**: a step entry whose role has `independent_of` and which directly follows another step entry is the verification stage of that entry — it creates no Step row. The producing step goes queued → leased → verifying → accepted | queued, and `verify` keeps taking the producing step's id. `claim_next` also offers verifying steps to the verification role of the pinned flow. Steps without a pinned flow (legacy rows) keep the old behavior.
- **D5**: independence and self-verify are judged against the session that actually last submitted the step (stored as `submitter` in `Step.payload_json`), falling back to the lease owner for legacy rows.
- **D6**: the loop count of a producing step is its reject-verdict count minus `loop_base` (in `payload_json`, default 0). The step's `max_attempts` is the verification entry's `max_loops` when it has a verification stage, else its own entry's. `attempt` mirrors the reject count.
- **D7**: `on_exhausted: human` sets a hold `loop_exhausted:<entry>` on the record and holds the run; releasing that hold through `release` writes a new `loop_base` equal to the current reject count and sets the run back to running. `fail` sets step failed, run failed, record status failed.
- **D8**: unchanged — two rejects naming the same failing clause hold the record regardless of max_loops.
- **D9**: guards are one table (`guards::ALL_GUARDS`) evaluated by one function `guards::evaluate(guard, ctx)`; `all_guards_have_an_evaluator` fails if a name lacks an arm. `tests_pass` evidence is self-reported JSON `{"check": ..., "exit_code": 0}` (see docs/ARCHITECTURE.md); submit evaluates the pinned entry's `requires` before any write, and a failed gate guard (`human.approve`, `verifier.accept`) holds the run with reason `guard_failed:<guard>`.
- **Run advancement**: accepting a step advances the run from its pinned snapshot — the next non-verification entry gets a step (role and name from the entry, max_attempts per D6, team copied), gate/file/land entries log `entry_pending` until C7, and the end of the flow marks the run done and the record status `done`.

## C6 validator rules (2026-11-30)

- The validator now enforces what the engine relies on: `on_exhausted` ∈ {human, fail}; `max_loops >= 1`; `on_reject` names the step entry immediately before; a step whose role has `independent_of` follows a step entry and names an existing role; `human.approve`/`verifier.accept` in `requires` need a matching earlier gate/verification stage; a `file` entry follows a step entry and its `into` names an existing workflow whose `applies_to` equals the kind and which belongs to a team; `land.by` names an existing role; a gate's `then.status` is not empty; a trigger is `created` or `schedule: <cron>` accepted by the in-tree parser; teams reference existing roles and workflows. Each rule has one fixture and one test in tests/c6_validator.rs asserting the file:line message.
- **Example fix**: examples/hboard/workflows/roadmap-planning.yaml reordered so the `file` entry directly follows the `planner.decompose` step (the rule requires it); no entry was added or removed.

## C7 gate, file and land entries (2026-11-30)

- **D10**: reaching a gate entry creates a step with role `human`, name `gate:<guard>`, state `awaiting_approval`, plus an Approval row whose summary is auto-written (record title, last submitted evidence, run and step names, hash). The web UI decide path now calls `Engine::decide_approval` (one transaction) instead of writing the store directly. Approve: step accepted, `then.status` written to the record (a gate's status wins over the end-of-flow `done`), run advances. Decline: hold `approval_rejected:<note>`, run held. Gate steps are never offered by claim_next.
- **File entries**: a step directly followed by a file entry must submit evidence `{"items": [{title, criterion, cited?}]}` (else `bad_evidence`, no state change); at advance, one record per item is created (kind from the entry, linked back to the source) and `start_run_inner` pins it to the entry's `into` workflow, all in the caller's transaction. A file entry does not stop the run — advancement continues past it.
- **Land entries**: only `awaiting_landing` + `landing_requested` event (proof/conflict is N5; see docs/KNOWN_GAPS.md).

## C8 multi-project daemon (2026-11-30)

- **Hosting**: the daemon builds one store + one engine per entry of `projects` in daemon.yaml (each with its own db_path and .hboard/), ticks every engine in the sweeper, and `hboard daemon --check` validates every project. With no projects configured, the single default project is used as before.
- **Resolution**: the shim sends `X-HBoard-Project` from `HBOARD_PROJECT` (optional; no tool name or schema changes). No header + one project = that project; no header + several = `project_required`; unknown name = `unknown_project`. The web UI selects with `?project=` (switcher shown only with several projects) and defaults to the first; the UI secret is shared.
- **Tokens**: migration 3 adds `agents.project`. `hboard token create --project <name>` (required when several projects are configured) writes the agent into that project's database, stamped with the project — tokens now live in the same store the daemon authenticates against. A token whose project differs from the resolved engine's gets `wrong_project` at join; legacy rows with empty project match any single-project daemon. `hboard token revoke` revokes in every project database. `hboard mcp-config` and scripts/probe-shim.* carry `HBOARD_PROJECT`.

## C9 needs-you page shows the new states (2026-11-30)

- **Store**: `Store::list_holds()` returns every held target with its reason; the SQLite adapter reads the `hold_json` column of records (one hold per record).
- **API**: `GET /v1/needs-you` now returns `holds` (filtered to the resolved project's `{project}#` prefix and `team:` targets), gate approvals, needs_check steps and spec rows in draft/waiting status, alongside the existing lists.
- **UI**: the index page renders holds with the three action forms (release / reopen / withdraw) posting to `POST /v1/holds/{target}/{action}`; the target is percent-encoded (`#` in record ids). The action routes require the UI cookie and refuse bearer tokens (`hold_action` helper). All agent-written text (hold reasons, titles) is HTML-escaped; a `<script>` fixture is covered by tests.
- **Tests**: crates/hboard/tests/c9_web.rs — `needs_you_shows_holds_gate_approvals_needs_check_and_waiting_spec` (visible text for each reason family: `loop_exhausted:*`, `approval_rejected:*`, `guard_failed:*`, clause rejected twice) and `hold_forms_need_the_ui_cookie_and_act` (cookie required, bearer refused, release/reopen/withdraw change the record status).

## C10 conformance, docs, real-process test (2026-11-30)

- **Port 0**: `listen: 127.0.0.1:0` is accepted; the daemon binds, resolves the real address with `local_addr()` and prints `listening on <addr>` as its first stdout line (plain `println!` + flush, before `axum::serve`), so a test or service manager can read the port from stdout.
- **Real-process test**: crates/hboard/tests/daemon_process.rs spawns `env!("CARGO_BIN_EXE_hboard")` with `daemon`, a temp HOME, a temp project whose `.hboard/` is copied from the repo's, and `listen: 127.0.0.1:0` in `$HOME/.hboard/daemon.yaml` with one explicit project. It reads the listening line, then drives plain HTTP only: join builder (claude model, anthropic family) and reviewer (gpt model, openai family), claim/submit, one reject (loops back per `on_reject`), resubmit, one accept, and asserts the record is `done` via `GET /v1/records/{id}`. The process is killed at the end. Nothing here ran against a real MCP client or harness.
- **Docs**: CONFORMANCE.md rows 7-19 refreshed plus a phase C table; TEST_MATRIX.md phase C section; KNOWN_GAPS.md KC0-KC10 closed (K8-land stays open, deferred to N5); ARCHITECTURE.md updated for gates/holds/multi-project/port 0. scripts/demo.* run from an explicit project rooted at the demo dir (daemon loads its `.hboard/`) and walk through a gate decision on the spec-change workflow.

## C11 filing: POST /v1/records, New item form, hboard file (2026-11-30)

- **Endpoint**: `POST /v1/records` is UI-cookie-only — a bearer role token gets `wrong_credential`, a missing cookie gets 401 `no_ui_cookie`, and a foreign `Origin` (against `Host`) gets 403 `foreign_origin`, same rule as `/login`. It accepts JSON (the CLI) or a urlencoded form (the web form); a form post gets `303 See Other` back to `/?project=<p>`, JSON gets `{"ok":true,"result":{record_id,run_id,step_id}}`. Filing goes through `Engine::file_record` in one transaction, so a run is pinned and its first step queued atomically.
- **UI**: the board page has a "New item" section (kind/title/criterion/workflow/cited) posting to `/v1/records`; the `/` route already requires the UI cookie, so the form is behind the login wall. CSP `form-action 'self'` already covers it.
- **CLI**: `hboard file --title --criterion [--kind --workflow --cited --source --project --url]` reads the UI secret from `~/.hboard/ui-secret` (refuses group/other-readable modes, never prints or writes the secret) and posts to `--url` / `HBOARD_URL` / `http://127.0.0.1:7878`. It prints only `record:` / `run:` / `step:` lines.
- **mcp-config**: `--harness codex` now prints a TOML `[mcp_servers.hboard]` block (`command`, `args`, `env_vars`) instead of JSON; `--harness claude-code` stays JSON (`.mcp.json`). Test `codex_mcp_config_is_toml_not_json`.
- **daemon_process.rs** now sets up entirely through the binary's own subcommands (`hboard token create`, `hboard file`) — no direct database seeding in the test.
- **Correction**: the C0 commit message says "5 regression tests fail on ece3691"; the verified number is **4 of 5** (running tests/c0_bugs.rs against ece3691: `claim_skips_blocked_step_and_claims_next`, `verify_corrected_retry_after_invalid_applies`, `verify_reject_without_clause_leaves_no_verdict`, `verify_unknown_decision_leaves_no_verdict` fail; `claim_reports_unapproved_spec_when_nothing_else_claimable` passes). The commit message is left as pushed (no history rewrite); this entry is the correction of record.

## H2 limits and rate control (overnight, 2026-11-30)

- `[limits]` in daemon.yaml with the prompt 3 defaults (body 1 MiB; summary/evidence/note 16 KiB; criterion/fact/learning 8 KiB; title 200 chars; list_items page 200; 8 sessions/agent; 200 pending approvals/project; 50 rps burst 100). Applied to every hosted engine at daemon start.
- `too_large` maps to HTTP 413, `rate_limited` to 429 with `retry_after_ms`; both are JSON `{"ok":false,"error":{...}}`, which the shim already turns into MCP `isError` tool results (tested). DN-1: the rate limiter is a token bucket on the daemon's injected clock (second granularity), held in memory per token hash; the sustained rps and burst are both enforced as bucket capacity/refill.
- DN-2: sanitizing (NUL/control except \n \t, ANSI CSI/OSC stripped) happens after the byte-limit check, on the raw input, before storing; limits are checked on the raw input.
- Session cap counts all sessions of the agent (no end-of-session concept exists yet), so the cap is on total joins.

## H5 logging (overnight, 2026-11-30)

- tracing/tracing-subscriber removed (prompt 3 H5: no tracing crate; only 3 call sites existed). New in-tree JSON-lines logger `crates/hboard/src/log.rs`: level from HBOARD_LOG (default info), one JSON object per line (ts/level/msg + structured fields), stderr by default or appended to HBOARD_LOG_FILE created/tightened to mode 0600. DN-3: a poisoned log lock is swallowed, never fatal.
- One info line per tool call in call_tool with tool/project/code/ok/duration_ms — never the token or body. Test logs_never_contain_secrets drives join/login/submit/request_approval with canary token, secret, evidence and summary and asserts none appears, lines are JSON, and the file is 0600.
- verify scripts now redirect the throwaway daemon's stderr separately so stdout's first line stays "listening on <addr>".

## H3 graceful shutdown + lock file (overnight, 2026-11-30)

- `shutdown_grace_seconds` (default 10) added to daemon.yaml. On SIGTERM/SIGINT: axum graceful shutdown stops accepting and finishes in-flight requests, the daemon waits (up to the grace) for the current sweep to finish, runs PRAGMA wal_checkpoint(TRUNCATE) on every project database, drops the lock files and exits 0. DN-4: WAL + busy_timeout were already enabled at SqliteStore::open, so the checkpoint test applies directly.
- Lock: `<db>.lock` per project database, `File::try_lock` (rustc 1.100), pid written inside; a second daemon on the same db prints the holder pid + path and exits 3. flock is released by the OS on SIGKILL, so a killed daemon's lock is taken over automatically (tested).
- Tests (real binary, temp HOME, port 0): sigterm_exits_zero_and_checkpoints_wal, second_daemon_on_same_db_exits_3_naming_holder, sigkill_lock_is_taken_over, sigterm_during_requests_completes_and_exits_zero (20 in-flight calls, >=10 well-formed responses, exit 0). Ran 3x each.

## B6 clock robustness (overnight, 2026-11-30)

- DN-8 (B6 boundary pinned): `lease_expires_at <= now` means expired, i.e. `expires_at == now` IS expired (string comparison, UTC seconds). Pinned by lease_boundary_pinned.
- DN-7: cron has no time-zone field and is evaluated in UTC only, so no DST shift applies; pinned by cron_month_end_and_leap_day. Missed slots collapse to one fire per tick (catch_up=skip semantics; the fire key includes `now`), pinned by cron_missed_fires_collapse.

## N4 resources with capacity, queue and lease (overnight, 2026-12-01)

- `uses:` is allowed on step entries only. The earlier validator rule that rejected any `uses` (E-CFG-026 "not supported") now means: not a non-empty list of strings, a duplicate name, a name missing from resources.yaml, or `uses` on a gate/file/land entry. Capacity < 1 is E-CFG-039, lease_minutes < 1 is E-CFG-040 (resources.yaml). The design's "validator rejects inconsistent lock order" rule is replaced by all-or-nothing acquisition: claim checks every listed resource first and creates all leases in the one claim transaction, so a busy resource leaves zero partial leases (pinned by all_or_nothing_acquisition).
- Queuing is oldest-first (list_queued_steps ORDER BY rowid ASC); a full resource skips the step and surfaces typed `resource_busy` when nothing else is claimable. DN-10 recorded that a holder could re-claim a newer step while an older waiter sat queued, and only lease expiry bounded that wait. DN-92 closes it: the older waiter stays reserved, and a waiter with no session stops blocking after that resource's `lease_minutes`. See docs/KNOWN_GAPS.md (N4-starvation).
- Lease lifecycle: acquired at claim, renewed by any call of the holder (heartbeat path), released at submit, at verdict, on hold (record or guard_failed), on withdraw, on sweeper expiry (tick deletes expired rows) and when the step is swept to needs_check. Resource leases are per step, table resource_leases (migration 4, SCHEMA_VERSION 4); the Store trait has five methods with a default "not supported by this adapter" error so future adapters must opt in (W6 conformance runs against SqliteStore).
- Invariant I10 added to tests/invariants.rs: active leases per resource <= capacity, checked after every random op; the invariant world injects a capacity-2 resource used by the coding-task builder step so random ops exercise acquire/release.

## S1 embedded app bundle under /app/ (work order 2, 2026-12-01)

- DN-13: the bundle is embedded at build time by crates/hboard/build.rs (std-only) from app/dist when it has an index.html, else the committed app/placeholder; HB_APP_SOURCE records which. HBOARD_APP_DIR switches serving to a folder read per request; the folder path itself is captured once at start-up into ApiState.app_dir (so tests never race on the process env), and a missing index.html there is E-CFG-041, refused before binding. /app/ is public (no login) by design because the app must load before sign-in; the bundle carries no data and no secret (stated in app/README.md).
- Cache rules: file names with an 8+ hex-char run before the extension are immutable; index.html and the SPA fallback are no-cache with an ETag (bundle hash + path) and answer 304; everything else no-cache. The legacy no-store middleware skips /app by explicit path-prefix check, never globally.
- b1_readme's doc set skips docs/WORK_ORDER_2.md only (DN-11, Q1); every_error_code_is_documented now also scans crates/hboard/src/app.rs so daemon-side codes (E-CFG-041) are covered.

## S2 hboard up, init from the binary (work order 2, 2026-12-01)

- DN-14: token commands resolve the URL from S3 (they become HTTP clients there); in S2 only up/status/file use resolve_url, since token still writes the db directly.
- DN-15: up tests pre-write daemon.yaml with listen 127.0.0.1:0 (the default fixed 7878 would collide between parallel tests); init never overwrites it, which the test also asserts.
- DN-16: b1_readme's doc set now excludes every verbatim order document (name contains `_ORDER`): WORK_ORDER_2.md (DN-11) and the UI agent's docs/UI_AGENT_ORDER.md, which references app/docs/UI.md files that the UI agent creates later. The UI agent's own files were not touched; this only widens the existing exemption to the same class of file. README.md and all other docs/*.md remain scanned in full.
- The status exit-2 hint changed from "start it with: hboard daemon" to "hboard up" (message change; b5_status assertion updated, listed in Deviations).

## S3 enroll + tokens through the daemon (work order 2, 2026-12-01)

- DN-17: revocation is a soft delete (migration 5, `agents.created_at`/`agents.revoked_at`) so the owner list route can show created/revoked as the work order asks. `get_agent_by_token_hash` and `list_agents` filter `revoked_at IS NULL`, so a revoked token is refused `bad_token` on its next call exactly as before; the W6 conformance suite pins both the hard `delete_agent` (rotate's transaction) and the soft `revoke_agent` (default impl = hard delete for adapters without the columns). Re-enrolling after a revoke purges the revoked row inside the create transaction.
- DN-18: `hboard enroll` harness files: claude-code writes `.mcp.json` (the exact `mcp_json_claude_code()` object behind `mcp-config`, env placeholders only — never the token), codex writes `config.toml` containing `grants_codex()` output; both go into `--dir` (default `.`), existing files are kept and reported `kept`. Default `--harness none` (smallest reversible choice). The env block is printed once in bash and fish form; `--env-file` writes it mode 600 and prints only the path; `--json` prints one object.
- DN-19: the token CLI prints today's lines unchanged in both paths; when a daemon answers but `~/.hboard/ui-secret` is unreadable, the client path falls back to direct (with the `direct_db` line) rather than failing — a daemon running implies the file exists, so this is only a safety net. The direct path does not re-validate the role against roles.yaml (as before S3); the owner route does.
- DN-20: shim autostart spawns `current_exe daemon` (works when the shim runs as `hboard mcp`; the standalone `hboard-mcp` binary has no `daemon` subcommand, so it is a no-op there), only for hosts exactly `127.0.0.1`/`::1`/`localhost` with `~/.hboard/daemon.yaml` present and no answer at the URL; the child pid is recorded in `~/.hboard/autostart.pid` (mode 600, not a secret) so tests/operators can stop exactly that daemon; when `HBOARD_URL` is unset and the daemon bound an ephemeral port, the shim follows `~/.hboard/daemon.addr`.

## S4 peer address, public_url, listen rule, login limiter (work order 2, 2026-12-01)

- DN-21: gate order on every owner/UI route is peer (403 source_not_allowed) → role token (403 wrong_credential) → cookie (401 no_ui_cookie); POSTs then run the Origin/Host check. The page routes `/` and GET `/login` keep their existing shapes (303 to /login without a cookie; public form) plus the peer check. The amendment's 401/403 wording lists the behaviors, not a precedence; this order satisfies both acceptance cases.
- DN-22: the failed-login limiter is a small dedicated sliding-window table per peer (5 per 60 s, cap 1024 evicting oldest, injected clock) rather than the H2 token bucket — the H2 limiter has no reset-on-success and no eviction, so it did not fit. A correct secret is checked BEFORE the limiter, so it always succeeds and resets the counter; only failed attempts are limited and counted.
- DN-23: `public_url` is validated to be an http/https URL with host (optional port) and no path/query/fragment (E-CFG-042); origin_ok compares host AND port with scheme-default ports normalised, so a right host on a wrong port is refused. The UI cookie carries Secure iff public_url is https.
- DN-24: the route-table tests forge the peer with a test-only middleware layer inserting ConnectInfo (prod serves with into_make_service_with_connect_info, so the extension is the real socket address); no test binds a non-loopback interface.
- Amendment 1 applied: GET /v1/needs-you, /v1/board, /v1/records/{id}, /v1/events are gated (401 no_ui_cookie / wrong_credential / 403 source_not_allowed); /v1/events keeps Cache-Control: no-store via the global middleware. Bare-calling tests (b5_status, c8_projects, daemon_process, f1_login) got a Cookie header — changed inputs only, assertions untouched; h7_doctor's wildcard-listen case got stricter (Fail + exit 2 without the flag, warn-only with it) because S4 makes the refusal real — recorded in Deviations.

## S5 device sessions and pairing (work order 2, 2026-12-01)

- DN-25: the file UI secret is accepted from loopback peers only (127.0.0.0/8, ::1). A tailnet peer (100.64.0.0/10, fd7a:115c:a1e0::/48) that passes the S4 peer check still gets 403 pair_required on /login with the correct secret, and its file-secret cookie is refused (401 no_ui_cookie) on gated routes. Logging in from loopback mints a device session, so the cookie carries a device token, never the file secret.
- DN-26: the pairing link is piped to `qrencode -t ANSIUTF8 -o -` on stdin; the link never appears in argv (process lists). QR is printed when --qr is given, or on a terminal without --no-qr and qrencode exists on PATH; otherwise one line plus the link. The link host prefers daemon.yaml public_url, else the resolved daemon URL.
- DN-27: bad POST /pair attempts share the /login sliding-window limiter (same table, same 5/60 s/429), keyed by peer; a successful pair resets it. 20 concurrent POSTs with one code give exactly one 200 (atomic consume) and the rest 403/429.
- DN-28: the in-memory active-device set (token hash -> (id, last_seen)) is updated synchronously on pair and revoke and rebuilt from devices.db at daemon start, so a revoked device is refused on its very next call, before and after a restart. Idle expiry (device_idle_days) is checked against the injected clock; activity is written at most once per 60 s per device. A token hash that misses the map is looked up in the store once, so a revoked device answers 403 device_expired (not wrong_credential) on both cookie and Bearer.
- DN-29: devices.db is a separate store (own schema v1, WAL, busy timeout, mode 0600 incl. sidecars) behind a DeviceStore trait in hboard-core with the SQLite impl in hboard-sqlite; it holds only SHA-256 hashes of device tokens and pair codes. Backup/restore/export deliberately leave it out (it is not a project db); doctor checks its mode and reports the active device count.

## Work order 3 (2026-12-01)

- DN-30: with a wildcard listen and no `public_url`, `hboard up` refuses to print any wildcard address (the error string does not quote it either) and prints a next line asking for `public_url`; exit code stays 0 because the daemon did start/attach — only the printed address is refused. With `public_url` set, that URL is what `up` prints. `hboard doctor` warns on wildcard listen without public_url. (W3-3)

## DN-31 — G2 follow-up: created_at on the approval row, not a filtered event query

- Question: how does GET /v1/needs-you get an approval's created_at without scanning every event on each poll?
- Choice: migration 6 adds `approvals.created_at TEXT` (nullable, so pre-migration rows keep the key absent); the engine stamps it at creation; the handler reads it from the row.
- Reason: a bounded column read is O(1) per approval regardless of event count; a filtered event query still grows with the log. Chosen over an indexed event query for that reason.

## DN-32 — W3-4 follow-up b: slim nested projections on /v1/needs-you

- Question: G1/G3 nested the full Step and Record structs, so fields_json, links_json and hold_json traveled on every poll.
- Choice: /v1/needs-you now nests only the documented fields — record {id, title, kind, workflow, status} (title extracted from fields_json, both omitted when unavailable) and step {id, name, role, flow_index, state}. G4 (/v1/records/{id}) keeps full Step structs, as its spec row documents.
- Reason: the needs-you endpoint is polled; the record detail endpoint is fetched on demand and its spec documents the full shape.

## DN-33 — W4-1: wildcard listen accepts loopback names on the same port

- Question: with `listen: 0.0.0.0:7878`, `origin_ok` compared Origin/Host against `0.0.0.0:7878`, so every loopback POST was refused (hboard pair 403, loopback browser foreign_origin).
- Choice: when the listen host is a wildcard (0.0.0.0, ::, empty), Origin/Host of `127.0.0.1`, `localhost` or `[::1]` on the SAME port are also accepted. No other host is added — DNS rebinding keeps the attacker's name in Host. Non-wildcard listens gain nothing.
- Reason: the host itself must be able to pair and use the UI over loopback; the peer check (source_not_allowed) is unchanged and still refuses non-loopback, non-tailnet peers.

## DN-34 — W4-2: pre-migration backup is a VACUUM INTO copy named after the source version

- Question: how does the daemon make migration 6 (and any future one) undoable in practice?
- Choice: before the first migration runs on an existing, non-empty database, write `VACUUM INTO '<db>.pre-v<source_version>.bak'` (consistent image, mode 0600), skip when the file already exists (at most one copy per source version), and log one line with the path at daemon start (SqliteStore::pre_migration_backup). doctor lists the copies as info rows. A fresh or already-current database gets no copy. This replaces the 9b793cc per-migration fs::copy named pre-v<target>.bak.
- Reason: VACUUM INTO is consistent under WAL and cannot be interrupted into a torn file the way fs::copy can; naming after the source version keeps exactly one copy per upgrade step.

- DN-35: 2026-12-02 docs cleanup. Removed the verbatim work orders 1 and 3, the amendment, every progress log, the overnight reports 1 to 6 and prompt 3 / the UI agent order (all finished; they stay in git history). Kept docs/WORK_ORDER_2.md (its rules are referenced by later orders), WORK_ORDER_7.md, FINDINGS_E2E.md and OVERNIGHT_REPORT_7.md until work order 8 closes. The locked phase N items (N3, N6, N7, N9, N13) were copied to docs/BACKLOG.md before prompt 3 was removed. References to the removed files in older entries above are historical.

## DN-36 — Archive completed work order 7 material

Work order 9 removed WORK_ORDER_7.md and OVERNIGHT_REPORT_7.md from the
working tree. The work order 7 progress file had already been removed.
FINDINGS_E2E.md retains open finding F-001. Git history retains the resolved
F-002 entry and its closure at `checkpoint/W8-2`. WORK_ORDER_2.md remains
the source for the standing operating rules.

## DN-37 — W10-2: aged approvals lead the needs-you list

- Question: `/v1/needs-you` listed approvals newest-first, so a night of waiting decisions sat at the bottom of the inbox.
- Choice: the `approvals` array only changes order. Rows whose `created_at` is older than `approval_reminder_hours` (the same threshold doctor already uses, default 24, compared with the daemon clock) come first, oldest first. The rest follow, newest first. An equal timestamp breaks the tie by approval id, ascending. A row with no `created_at` is not treated as aged. Holds, needs_check and waiting spec rows stay in store order. No field is added or removed.
- Reason: the owner should see the decisions that have already waited past the reminder before the ones that just arrived. The reminder hours are already daemon configuration, so the route does not grow a new knob.

## DN-38 — W10-1: the hold-closing event does not reuse the caller's key

- Question: reopen and withdraw must write the same closing event as release. Release stores the caller's idempotency key on that event, and reopen and withdraw already store that key on their own event.
- Choice: the closing event is kind `release` with result `{"target","held":false}` and a null idempotency key. It is written in the same transaction, after withdraw has placed holds on successors. It does not reset `loop_base`.
- Reason: one non-null key can belong to only one event, and invariant I4 counts keyed events against distinct keys. Reusing the caller's key would reject the insert or make a replay return the release payload instead of the reopen or withdraw result.

## DN-39 — W10-3: the pairing code leaves the page URL in a cookie named hboard_pair

- Question: the printed link has to keep working, and the confirmation page cannot run a script to strip the query.
- Choice: `GET /pair?code=` answers 303 to `/pair` when the code is still valid, and sets `hboard_pair` (HttpOnly, SameSite=Strict, Path=/pair, Max-Age=300, Secure when the UI cookie is). The form keeps the code in a hidden field. Every `POST /pair` answer deletes that cookie. An invalid, used or expired code stays on the original URL and sets no cookie.
- Reason: a redirect replaces the history entry without a script, and the cookie never has to be readable by the page. Clearing it on POST, including a refusal, drops the credential as soon as the browser submits the form.

## DN-40: W12-1 pairing notice page

- Question: a missing or refused pairing link was a bare paragraph, and the order does not name the title or how the forward link reaches 44 px.
- Choice: `GET /pair` with no code (400) and the HTML 403 from `GET /pair` and from `POST /pair` (a form post, or `Accept` containing `text/html`) are one page. The head matches the confirmation page. The title and `h1` are "Pairing link". The link is `<nav><a href="/app/">Open HBoard</a>`, so the existing `nav a` rule in `TOUCH_TARGET_CSS` makes it 44 px. The command in the spent sentence is plain text. Unknown, used and expired codes share that sentence and do not echo the code or the label. A JSON `POST /pair` keeps the previous `bad_code` body. A rate-limited POST stays the previous JSON 429.
- Reason: the owner on a phone needs one sentence and a way into the board. The status codes, the limiter, cookie clearing and the JSON contract stay.

## DN-41 — Remove the legacy dashboard and the finished work orders

The server-rendered board (`GET /legacy`, the placeholder-build root, its
forms and their 303 redirects) is gone. `GET /` always answers 303 to `/app/`
(query kept, `no-store`) for allowed peers; the app handles sign-in. A binary
built without the app serves a minimal placeholder page at `/app/` that says
how to build it. The server keeps two native HTML pages, `/login` and `/pair`
(with the pairing notice pages), both with 44 px controls. The `/v1/...` POST
routes no longer redirect: a urlencoded body is still parsed but every answer
is JSON. The tests that only exercised the legacy page were removed
(`b4_ui_journey.rs`, the HTML parts of c9, c11, h8, e2e) and the UI scripts
that drove it were trimmed. All work orders, progress files, reports and
FINDINGS_E2E.md were removed from the tree; F-001 moved to KNOWN_GAPS.md.
The standing rules of the work orders are now in the README under Working
with agents. Git history keeps everything, and the `checkpoint/*` tags stay.

## DN-42 — F-001: a finished request still gets a status line

- Question: `e2e_abuse` sends a complete request and shuts the write half. With about 100 cookies the daemon closed the socket and the client read zero bytes.
- Cause, measured on a raw TCP client that reads until EOF: hyper's HTTP/1 server has `half_close` false. After a successful parse, the extra read sees EOF while the message is still open and returns an error before the response is written. That hits every successfully parsed request when the client half-closes, including one ordinary cookie (status 0, clean EOF, no reset). Separately, hyper's `max_headers` is 100. `Host` plus 100 `Cookie` headers is 101 fields, which hyper answers with an empty 431 during parse, before the service runs. One `Cookie` header of 100 pairs is two fields, so it is the half-close case, not the header cap. A header-size sweep from 100 bytes through 256 KiB under the same write shutdown was also zero bytes, and 256 KiB is under the parser buffer, so it was not a size limit. Without the write shutdown, a parsed request returned 401 JSON `no_ui_cookie`. No handler panicked, and the daemon stayed up.
- Choice: the daemon accept loop uses `hyper::server::conn::http1::Builder` with `half_close(true)` and `max_headers(1024)`. Each accepted socket's address is inserted as `ConnectInfo`, the same extension `into_make_service_with_connect_info` used to insert (DN-24). In-process tests still use axum's `serve`. Before any handler, more than 100 header fields, or more than 64 cookie pairs across every `Cookie` header (empty segments do not count; a value that is not UTF-8 counts as a flood), is 431 `headers_too_large` with a short JSON body, the usual security headers, and `Connection: close`. That refusal does not call the login limiter.
- Rejected: an IO wrapper that hides read EOF until a response byte is written (incomplete requests and a header read that never finishes); treating a 1000-pair flood as a login; relying on hyper's empty 431 (no JSON body, and it never reaches our handlers); enabling hyper-util `server-auto` or `http2` (that feature would turn HTTP/2 on for axum's hyper-util as well).
- Limits: above 1024 header fields hyper still writes its empty 431. That response has a status line and `Connection: close`, and it never reaches the login limiter. A normal UI request carries one cookie. `hyper`, `hyper-util` (`tokio` only) and `tower-service` were already in the tree through axum; they are now direct dependencies so the daemon can set the builder. No HTTP/2.

## DN-43 — WO-16 role metadata

The optional role title and description share a 400-character Unicode limit and
the E-CFG-045 validation code. Existing role files load without either field.
Doctor warns when a role description is missing or blank.

## DN-44 — WO-16 owner settings and about

The owner API reports the bound listen address and an allow-list of settings and
version fields. Paths are canonicalized at startup and project paths outside the
daemon data directory are omitted. The device store contributes no fields.

## DN-45 — WO-16 identity and session projection

The selected project supplies configured roles and enrolled identities. Each
identity has a machine list and one project membership today. Sessions inherit
their role from that membership and display their model as declared. Sessions
count as quiet after half the configured inactivity interval and as at risk
when they reach the full interval. Revoked machines remain visible with zero
live sessions.

## DN-46 — Content identity and publication

The v1 SHA-256 input is the UTF-8 prefix `hboard-content-v1\n` followed by
compact JSON for the pair of body string and structured fields. Object keys
are sorted recursively and array order is preserved. Document and revision
IDs address immutable revision records. Equal bodies and fields share a
digest even across revision IDs. Links and authorship are revision metadata.

## DN-47 — Coordinate stays off the shipped examples

- Shipped examples do not list `coordinate` under a role's tools. `ask` is experimental and its gate is All, so every role's generated grant includes it, and the default tools/list omits it.
- `answer_question` and `pass_up` are granted only when that role's tools list contains the word `coordinate`, and only under `HBOARD_EXPERIMENTAL=1`.
- The default tools/list scan for the substring "answer" does not see `answer_question`, because that name is absent from the default list.

## DN-48 — A waiting question blocks the inactivity sweep

- Inactivity does not sweep a leased step that has an open or passed question.
- Lease expiry still sweeps that step and withdraws those questions in the same transaction, before `tick_mid`.
- Answering a question does not end the lease.

## DN-49 — Question size, the unanswered cap, and what an event stores

- A question is at most 2 KiB, an answer at most 8 KiB, and a pass-up note at most 2 KiB. The note is checked and not stored.
- A step may have at most 5 questions in `open` or `passed`. Over the cap and over the byte limit both return `too_large`.
- Events and log lines carry ids and state only. A replayed answer reads the answer text back from the row.
- The questions table is migration 12. Migration 10 is content drift and migration 11 is session_loops. Those rows are not rewritten. `SCHEMA_VERSION` is 12. The question invariant is I15. I12 stays the resource waiter (DN-92), I13 stays ships_in, and I14 stays the content pointer.

## DN-50 — Proposed: enroll stores the role token for launch

Status: proposed. Not accepted. The owner reviews this before it is treated as a decision.

- Question: `hboard launch` has to start Claude Code or Codex with the role token, without putting the token in argv, and without a second command the owner has to discover.
- What shipped, because work order 13 requires the file: `hboard enroll` writes `~/.hboard/env/<role>.env` mode 0600 and creates that directory mode 0700. `hboard launch` reads the file only when the file is mode 0600 and the directory is mode 0700. It sets `HBOARD_TOKEN`, `HBOARD_URL`, `HBOARD_PROJECT`, and `HBOARD_HARNESS` on the child with `Command::env`, then execs the harness. The parent environment is not changed. `--env-file` still writes the caller's shell block to the path the caller names (mode 0600). The parent of that path is not chmodded. `~/.hboard` itself is not chmodded.
- Concern: a mode 0600 file is readable by any process of the same user, and it survives a backup of the home directory. The child environment is visible to `ps eww` and to `/proc/<pid>/environ`. The standing rule that the token never appears in `ps` is applied here to the argument list, the same reading DN-26 uses for the pairing link. The environment is the channel the harness already uses.
- Not done: no keychain, no encryption, and no extra daemon. Those would be a new design.
- Until this is accepted or replaced, the README states that the file exists and that this entry is only a proposal.

## DN-51 — Harness limits and the first-run commands

Checked on 2026-12-02:

- Claude Code permissions: <https://code.claude.com/docs/en/permissions>
- Claude Code settings: <https://code.claude.com/docs/en/settings>
- Codex CLI reference: <https://developers.openai.com/codex/cli/reference> (`--config` and `-c` are `key=value`, not a path to a file)
- Codex config: <https://developers.openai.com/codex/config-basic>, <https://developers.openai.com/codex/config-reference>, and <https://developers.openai.com/codex/mcp>

Choices:

- A harness is a property of a session. The project's roles file does not pin a role to one harness. Builder on Codex and reviewer on Claude Code are both generated. The reverse remains valid.
- Claude Code evaluates deny, then ask, then allow. A role with `write` gets `Edit(<worktree glob>)` in allow and does not also deny `Edit`. That pre-approves the glob. Other edits still prompt. A role without `write` denies `Edit`. The generated file does not set `sandbox.enabled`. Its comment says it is not an OS sandbox.
- Codex gives a role with `write` the value `sandbox_mode = "workspace-write"`. `writable_roots` only adds directories, so the worktree glob is not a write limit. A role without `write` gets `read-only`. Codex has no `Bash(<check>)` allow-list, so the role check command is not enforced by this file. The comment says so.
- Enroll and launch print `codex --profile hboard-<role>`. The profile file is `$CODEX_HOME/hboard-<role>.config.toml`. When `CODEX_HOME` is unset, that is `~/.codex`. Enroll copies the role file there and does not change the mode of `CODEX_HOME`. `hboard mcp-config` stays the generic MCP block and does not set `sandbox_mode`.
- The generators live in `crates/hboard/src/grants.rs`. `board_tools_for` stays in `crates/hboard/src/lib.rs`. The early note that the mapping lives in `main.rs` is historical.
- Same-family refusal happens on `verify` of a verifying step, with error code `same_family`, when the reviewer session's family matches the builder. Claiming that verifying step still succeeds and returns the step in `verifying`. The work order 13 test drives the real HTTP path and asserts the refusal on `verify`. The check was not moved.
- A running daemon is stale when its `/v1/status` version or commit differs from this binary. The stderr line says "differs", because commits are not ordered. `hboard up --json` adds `stale` and keeps exit codes 0, 1, 2, and 3.
- `hboard restart` and `hboard stop` signal a process only after `/v1/status` proves it is an hboard daemon, the pid is alive, the uid is the current user, and the lock pid matches when both exist. A listener that is not hboard exits 3 and is not signalled. When nothing is listening, `stop` exits 0 and prints `hboard: no daemon is listening; stop is a no-op`. Restart then starts a daemon. If the process does not exit before the wait ends, the command reports that and does not send SIGKILL or start a second daemon. Restart prints one line and does not repeat the `up` banner.
- A project directory is one whose `.hboard/` contains roles.yaml. `up`, `daemon`, `init`, `validate`, `enroll`, `doctor`, and `grants` refuse, with exit 2, when that `.hboard/` is the daemon home, before they do anything else. Config errors printed by those commands name the full path. Validator messages inside the core crate stay relative.
- `hboard enroll` prints one shell: fish when the basename of `$SHELL` is fish, otherwise bash. `--shell bash` or `--shell fish` overrides. `--all` enrolls every role, sorted by name, one token each. A 409 without `--rotate` exits 4 and stops the loop. `hboard launch` reads `./.hboard/harness/`, not a custom enroll `--dir`.
- Reachability and bind warnings go to stderr. A configured port of 0 is not a bind mismatch. Doctor talks to a live daemon only when this binary's ui-secret gets HTTP 200 and `ok: true`.
- When `qrencode` is missing, `hboard pair` prints install hints for `brew install qrencode` and `apt install qrencode`. The link stays on qrencode's stdin, never in argv. Stdout always says the link is valid for 5 minutes and works once.

A pending gate binds a proposal to one adapter and revision. Approval
commits the pointer, approved mirror, and publish job in the engine
transaction. The approval ID is the stable job ID. The publisher reads the
approved mirror, releases the database lock before adapter calls, and
retries with a capped exponential delay. An interrupted or competing
publisher can replay a write, so adapters must make identical writes
idempotent. Canon can read the verified approved mirror during an outage.

## DN-52 — KC12: hostile text is stored in the DN-2 form

- Question: KC12 asks for an engine-level test that hostile item and evidence text is stored verbatim and changes nothing. DN-2 already strips NUL, C0 controls other than newline and tab, DEL, and ANSI CSI/OSC after the byte-limit check and before storing.
- Choice: keep DN-2. The test pins both sides. Title, criterion, evidence, the approval summary (`request_approval`'s only free-text argument), the verify note, learning text and fact text round-trip as `sanitize_text` of the input. Cited spec ids, the source note, `failing_clause` and `reason_code` are not sanitized and round-trip byte for byte, including NUL and CR. Over-limit input is `too_large`, checked on the raw bytes, and writes nothing. A following valid call behaves as if the rejected one never happened. No corpus string creates a hold, decides an approval, or adds an event beyond the one that call already documents. Backup, restore and NDJSON export keep those stored bytes, and every export line is JSON that re-parses to the same line.
- Rejected: storing the stripped controls as the raw input (that contradicts DN-2); rejecting a NUL instead of stripping it (DN-2 strips, and KC12 allows a NUL to be rejected); driving `decide_approval` decline as the "reject reason" path (a decline creates a hold by design).
- Limits: "verbatim" on a sanitized field means the DN-2 form, not the raw input. A name that DN-2 must change (NUL, CR, DEL, ANSI, other C0 controls) and a name that must stay identity (injection, HTML, SQL, paths, bidi, zero-width, emoji, newline, tab) are both pinned, so a silent sanitizer edit fails. `serde_json` leaves DEL (`0x7f`) raw inside a string and escapes the other stripped bytes, so sanitizing an encoded evidence blob drops a DEL inside the note and leaves every other corpus byte. `POST /v1/records` still splits `cited` on commas and trims each piece before the engine stores it (the CLI contract); one cited string that contains a comma is several ids. Tool error text and the daemon log must not contain the raw sample. `read_item` returning the stored text is the round-trip, not an echo.

## DN-79 — Named identities span project stores

- A named identity holds one token and one role in each explicitly assigned project. The CLI accepts `hboard token create --name relay --project alpha:builder --project beta:reviewer`. The legacy `--role --machine [--project]` form keeps its output and agent IDs. Named identities use an opaque agent ID and can be reissued after revocation. `hboard token show` lists the project rows and roles. `hboard token revoke --name relay` visits every store.
- Migration 9 adds nullable `agents.memberships`. Each identity row carries the expected project-to-role map and the same SHA-256 hash. Legacy rows have NULL membership metadata. Each call authenticates against its selected project, and join can distinguish a credential active in another project from an unknown credential.
- A file lock beside the first configured project database serializes named identity creation and revocation across the daemon and direct CLI. SQLite transactions stay local to each database. If an insert fails, creation revokes preceding inserts by hash and withholds the secret. An interruption or failed rollback can leave rows behind. Doctor checks surviving active rows against their declared memberships, including when a single project was restored. It reports names and projects without credential material.
- `~/.hboard/daemon.yaml` accepts `roles_library`, a directory relative to the daemon YAML when given as a relative path. The directory contains a roles.yaml file with named roles and nonblank descriptions. A project role can refer to one with `use: builder`. Its tools, reads and writes can be reduced, and it can add an independence requirement or override title and description. The role resolves before project validation.

## DN-91 — Needs-you stays inside the debug budget at 5,000 pending approvals

- Question: `GET /v1/needs-you` at 5,000 pending approvals missed the debug p95 budget of 200 ms. On this machine the old handler measured p50 180.9 ms and p95 211.4 ms. The time was inside the handler: each comparison re-parsed `created_at`, each approval was built as a `serde_json::Value`, and serde then wrote the 5,000-row array.
- Choice: keep the DN-37 order and the same JSON bytes. Parse each `created_at` once. Project each approval into a struct whose field order matches the old sorted-key object, and write those approval bytes directly. `needs_check`, `holds`, and `waiting_spec_rows` still go through serde. Field order stays `approvals`, `needs_check`, `holds`, `waiting_spec_rows`. No new query parameter and no pagination. The fields the app already reads are unchanged.
- Rejected: `spawn_blocking` or a second read connection (one request already runs the handler to completion); a page size or a new query parameter (the app contract); loosening the 200 ms assert; a SQL join of steps and records (a quiet debug run after the direct write is p50 77.1 ms and p95 83.5 ms).
- Limits: a questions array is not part of this response. When one lands it is an additional field after `waiting_spec_rows`, and the DN-37 approval order stays. Release on the same machine, after this change, measured p50 18.2 ms and p95 20.0 ms. The debug budget stays 200 ms.

## PL-51 — Enrollment binds a shim to each selected project

- Repeated `--project` flags enroll the selected role in every named project through the existing named-identity endpoint. Enrollment names the identity `<role>/<machine>`, so `--all` can still enroll one identity per role. One `HBOARD_TOKEN` value covers the entire selection. The first flag stays the shell's default project for direct shim use, and JSON lists all selected projects.
- Claude Code's `.mcp.json` and the Codex role profile bind `HBOARD_PROJECT` in each server entry. Each server inherits the same token variable. Generated permissions use the project-specific server names. Claude launch passes the generated MCP config explicitly. The daemon still checks the token's membership and permissions on each project.
- The generators sort the server definitions by project. Enrollment keeps matching files and asks the operator to move conflicting files before issuing a token. Existing single-project enrollment retains its file bytes, output shape, and rotation path. For a multi-project identity, revoke `<role>/<machine>` with `hboard token revoke --name` before re-enrolling. Multi-project CLI names must be printable ASCII without surrounding whitespace, single quotes, or Claude Code variable expansion syntax.

## DN-92 — The oldest resource waiter is served before a newer step

- Question: DN-10. With a capacity-1 resource, a holder can release the lease and re-claim a newer step by record id. The older queued step keeps waiting. Only lease expiry used to bound that wait. A waiter whose role has no session must not block every other role forever.
- Choice: acquiring a step's resources stays all-or-nothing. It also refuses when an older queued step, or an older verifying step that does not already hold a lease, wants any of the same resources and is still reserved. Older means a smaller `steps.rowid`. A waiter is reserved while a session of its role and team exists. A waiter with no such session is reserved only until its record `created_at` plus that resource's `lease_minutes`. Past that, a newer step may take the resource. The refusal is the existing `resource_busy`, and no partial lease is written. No new table and no new resources.yaml field.
- Rejected: a fairness table or a new migration (`rowid` and `created_at` already order the wait); a new reservation key in resources.yaml (the resource lease length is already the bound); preemption of a live lease (heartbeat, submit, verdict, hold, withdraw, and the sweeper stay as they are); letting a targeted `claim_next` skip an older waiter.
- Limits: the reservation is measured from the record's `created_at`, not from the moment the resource became free. Two records filed in the same second are ordered by `rowid`. A claimable waiter keeps its place with no timeout. Lease expiry and the sweeper are unchanged.

## DN-53: Routing and validation codes

- `~/.hboard/daemon.yaml` gains `adapters:` and, per project, `content:`. A content key is `default`, a group (`roadmap`, `product`), or one kind those groups contain. The value is an adapter name. A project with no `content:` section uses the SQLite content store for every kind, which is the previous behavior.
- Unknown adapter name is E-CFG-050. A kind group routed to an adapter that lacks a required capability is E-CFG-051. An engine adapter that does not report transactions is E-CFG-052. A credential written in the file (`api_key`, `token`, `password`, `secret`, `credential`) is E-CFG-053. `api_key_env` is a variable name and is allowed. A content key that is not a group or a content kind is E-CFG-054. An adapter type that is not built is E-CFG-055. Engine kinds `task` and `spec_row` are not content kinds.
- `hboard validate` prints each problem as `file:line: message` and exits 1. Daemon startup exits 2. `hboard doctor` fails on the same text. The messages are fixtures in `crates/hboard-core/tests/routing_config.rs`.

## DN-54: Capability requirements, SQLite only

- A content route requires `durable_write`, `markdown_body`, and `typed_links`, in that order. `revision_history` is not required. An engine adapter must report transactions.
- Only the `sqlite` type is built. It reports those three capabilities and `revision_history`. It does not report `external_edit_detection`. Tests register other type names on `AdapterCatalog`. Registering the name `sqlite` does not replace the built-in profile.
- `GET /v1/settings` keeps `content_adapters` and adds `engine_adapter` plus `content_routing` (group, adapter, capability names) on each project. A project missing from daemon.yaml is one row, `default` to `sqlite`.

## DN-55: Drift does not change approved content

- Migration 10 adds `content_drift` (`doc_id`, `external_digest`, `external_json`, `detected_at`, `choice`). `choice` NULL means the Needs-you item is open. This does not rewrite migration 8 or migration 9.
- Reconcile runs in the daemon sweeper after the publish sweep, and on read of `GET /v1/records/{id}`. It marks drift only when the routed adapter reports `external_edit_detection` and the observed digest differs from the approved digest. A backend error or an adapter that cannot observe is not drift. Matching digests delete the row.
- A drifted document is excluded from canon selection. `GET /v1/records/{id}` adds `drifted`. `GET /v1/needs-you` adds `drift` after `waiting_spec_rows`, with `doc_id`, `external_digest`, `detected_at`, and `choices` `adopt` and `overwrite`. A later questions array appends after `drift`.
- `POST /v1/documents/{id}/drift` with `{"choice":"adopt"}` or `"overwrite"` is the choice. Adopt stages a proposed revision and a pending gate approval. It does not change `current_revision`, `current_digest`, or `approved_revisions`. Overwrite republishes the approved revision through the routed adapter and deletes the open drift row. Neither choice writes approved content directly. The flag stays until the digests match or overwrite clears the row.
- Reconcile does not enqueue another outbox row. A publish that fails once still publishes exactly once after it becomes due.

## DN-56: Backup sets, dir and command targets

- A set is a `VACUUM INTO` snapshot of one project database, an NDJSON tail in the `hboard export` format for events strictly after that snapshot's last event id, and `manifest.json` (project, schema version, binary version, last event id, file hashes, row counts). The tail is empty at snapshot time. No compression. The snapshot is the raw SQLite file.
- Targets are `dir` (a path) and `command` (an `argv` list). The daemon runs `command` with `Command`, not a shell. The child environment is cleared and then contains only `HBOARD_BACKUP_DIR` (the set directory) and `PATH`. A metacharacter in a path is one argument. A target failure is recorded with its time and does not fail the snapshot or the other targets.
- Files are mode 0600 and directories are mode 0700. The local staging directory is `{data_dir}/mirror/sets/{set_id}/`. `include` defaults to `projects`. `devices` and `tokens` are opt-in. A file named `ui-secret` is never copied.
- The sweeper drives `schedule` and `tail_every_minutes` with the injected clock. The first sweep that sees a schedule only records the next snapshot time. `hboard mirror run` snapshots immediately and does not reset that time. A tail refresh updates the local set and `dir` copies. It does not run `command` targets again.

## DN-57: Retention and verify

- `keep.daily` and `keep.weekly` count distinct UTC days and ISO weeks. The mirror deletes sets outside that budget. It never deletes the newest set, and it never deletes the newest verified set.
- `hboard mirror verify` restores the newest set into a temporary directory, runs the integrity and schema checks, compares row counts with the manifest, and then marks every delivery of that set id verified. A flipped byte fails with `backup_hash_mismatch` before restore.
- `hboard restore --project <p> --from-mirror <target>` uses the same guards as `hboard restore`: refuse a database a daemon holds, a newer schema, and a corrupt file. It also checks the manifest hashes. Exactly one of `--from` and `--from-mirror` is required.

## DN-58: Settings and doctor visibility

- `GET /v1/settings` adds a read-only `backup` object: `targets` (name, type, `last_success`, `last_failure`), `newest_set_age_seconds`, and `newest_set_bytes`. The browser does not receive a path, a command argv, or `last_error`.
- `hboard mirror status` may print a `dir` path and `last_error`. It never prints command argv.
- `hboard doctor` prints one info line per distinct adapter, `adapter {name} capabilities: {names}`. That line does not change the exit code. When `backup.schedule` is set and at least one target is configured, doctor warns `no verified backup set` until one is verified, or `newest verified backup set is older than twice the snapshot schedule` when the newest verified set is older than that. No schedule, or no targets, produces no mirror warning.

## DN-80: Shared claim selection

- Question: `peek_work` and `claim_next` must agree on what the calling session can take, and a peek must not lease a step or take a resource.
- Choice: `select_queued` and `select_verifying` are the read-only filters in the `claim_next` loops: the optional record filter, a hold on the record or on `team:<team>`, `after` ordering, the `spec_rows_approved` guard, and the verification-stage role. `peek_work` uses those functions. A blocked candidate is counted as held back. The per-harness lease cap forces `claimable` to 0. `claim_next` then calls `acquire_resources` unchanged, including the DN-92 older-waiter check. A peek runs that check and the capacity check without taking a lease. An unknown resource or a same-family clash stops the scan. The hook applies `task_limit` and `no_progress` before it keeps an unfinished lease, so a stuck lease can stop.
- Rejected: pulling the DN-92 check out of `acquire_resources`; a peek that takes a resource; putting record titles into the text the hook tells the agent to obey.
- Limits: `same_family` stays after a successful acquire. Moving it into the shared filter would write no lease and would keep scanning later steps. The property test checks that `peek_work.claimable > 0` exactly when `claim_next` returns a step, and that a peek writes nothing.

## DN-81: Session identification for the Stop hook

- Question: the hook knows the harness session id, not the HBoard session id, and one token can hold several sessions.
- Choice: option (a). After a successful `join`, the shim writes the HBoard session id into `~/.hboard/run/by-ppid/<parent-pid>`, mode 0700 on the directory and 0600 on the file. The body is the session id only. The hook reads the file for its own parent pid. A second distinct id for the same parent clears the file. A missing, empty, or foreign file allows the stop.
- Rejected: (b) passing the harness session id into `join` and storing it on the daemon; (c) treating the token's single open session as the answer and allowing the stop when several are open. A file that holds a token is not acceptable.
- Limits: the file holds no secret. When the hook cannot tell which session is its own, it allows the stop and exits 0. Two sessions on one token are covered by `two_sessions_on_one_token_stay_separate_and_fail_open`.

## DN-82: Loop settings shape

- Question: where the work-loop limits live, and what a role without them does.
- Choice: an optional `loop:` mapping on a role, beside `title`, `description`, and `use`. The keys are `max_tasks_per_session` (default 20, 1..=1000, E-CFG-056), `max_continues_without_progress` (default 3, 1..=100, E-CFG-057), `idle_wait_minutes` (default 30 when the role has `independent_of`, otherwise 0, range 0..=10080, E-CFG-058), and `wait_seconds` (default 120, maximum 300, 1..=300, E-CFG-059). A `loop` that is not a mapping, or that has an unknown key, is E-CFG-060. The message names the file and the line. A role with no `loop:` loads unchanged. Generated grant files for the existing example roles stay byte-identical. Routing already uses E-CFG-050 through E-CFG-055.
- Rejected: one daemon-wide setting; a required `loop` on every role.

## DN-83: stop_hook_active is not the stop

- Question: Claude Code sets `stop_hook_active` while a Stop hook is already blocking, and its own cap resets when a tool is called. The work loop continues many times on purpose.
- Choice: the hook parses `stop_hook_active` and ignores it. Role limits are the stop. Both harnesses get `{"decision":"block","reason":"..."}` on stdout and exit 0 to continue, and `{}` on stdout and exit 0 to allow. Exit 2 is not used. The decision order checks the task limit and the no-progress limit before an unfinished lease. Claude Code's Stop hook does not run when the person interrupts. Codex's Interrupt hook is not this command.
- Rejected: using `stop_hook_active` as the loop's stop; exit 2 with the reason on stderr.

## DN-84: How wait_for_work is exposed

- Question: the plan says new tools are gate All, and the generated grant files for existing roles must stay byte-identical. `wait_for_work` must still be reachable when the role has idle waiting on. `peek_work` is for the hook.
- Choice: the daemon accepts `peek_work` and `wait_for_work` for every role. Both are `experimental: true` and `ToolGate::Loop`. `board_tools_for` maps `Loop` to false, so generated grants omit both and the golden files stay byte-identical. The shim appends `wait_for_work` to `tools/list` only when `POST /v1/loop/policy` returns `idle_wait_minutes` greater than 0. That probe times out at 500 ms and omits the tool if the daemon is down. `peek_work` stays off the model list unless `HBOARD_EXPERIMENTAL=1`.
- Rejected: adding either tool to the generated grants (that changes the golden bytes); showing `peek_work` to the model by default.
- Limits: an enrollment written before PL-72 does not name `mcp__hboard__wait_for_work` in the harness grant. The shim adds it to `tools/list` only for a role whose idle wait is on, and only when the policy probe succeeds.

## DN-85: Session loop counters

- Question: where the per-session loop counters live, and how a harness restart treats them.
- Choice: migration 11 adds `session_loops` (session id, continues without progress, idle seconds used, state, reason, progress sequence). `tasks_submitted` is the count of `submit` events, not a column. A commit does not change `idle_used_secs`. Progress is the maximum event sequence of `claim`, `submit`, `verify`, or `heartbeat`. `GET /v1/agents` adds `loop` on each session: state, reason, tasks, continues, idle_used_secs. A stop for `no_progress` or `task_limit` writes a `loop_stop` event that carries ids only. Migration 9 is the membership column. Migration 10 is content drift and is not rewritten here. Session loops are 11, the next free number after that fetch. The applier runs any version that is not already recorded.
- Rejected: resetting the counters when the harness process restarts; storing the token in the session file; a column that `claim_next` would have to increment inside `machine.rs`.
- Limits: a missing `session_loops` row reads as working, with empty reason, zero continues, and zero idle. The submit count still comes from events.

## DN-59: phase extends roadmap_phase

- Question: plan 04 names a kind `phase`. The shipped kind is `roadmap_phase`, and the shipped workflows `roadmap-planning` and `roadmap-review` already apply to it.
- Choice: extend. The stored kind stays `roadmap_phase`. An input kind `phase` normalizes to that name. Existing records and workflows keep working. New fields are validated only when a revision is proposed. The link vocabulary applies to `epic`, `release`, `milestone`, `risk`, and `idea`, and to object-shaped links on a phase. A legacy bare-id array on a phase, a task, or a spec row stays valid and is not vocabulary-checked.
- Rejected: renaming `roadmap_phase` and migrating existing records. That would break the shipped workflows and every stored phase.
- Limits: `hboard file` of a phase with an empty workflow is ambiguous, because both `roadmap-planning` and `roadmap-change` apply. Callers pass `--workflow`.

## DN-60: independent_of stays one role

- Question: the challenger must be independent of both the roadmapper and the releaser. The config grammar takes one role in `independent_of`.
- Choice: do not change the grammar. The challenger has `independent_of: roadmapper`. The existing D5 `same_family` check compares the verifier with the session that actually submitted the step, so a roadmapper drafter and a releaser drafter are both refused when the challenger shares that family. Golden files and existing YAML stay byte-identical for the roles that did not change. There is no grammar change for a sibling work order to rebase.
- Rejected: extending `independent_of` to a list. The one-role form already covers both drafters through the submitter check, and a list would be a grammar change this order does not need.
- Limits: the independence rule is not weakened. A challenger of the drafter's model family is refused. The submitting drafter cannot give the verdict (`self_verify`). A second session of the drafting role cannot give it either (`wrong_role`). The owner submitter has no model family, so `same_family` does not fire on an owner proposal unless a session has claimed the verifying step.

## DN-61: accepted, for release_content_done

- A task is done and accepted when its status is `done` or `approved` and at least one of its steps is `accepted`.
- An epic that `targets` a release counts only when its status is `approved` or `done`, every task with a typed `part_of` link to that epic is accepted, and there is at least one such task.
- `release_content_done` reads other records: tasks whose links contain `ships_in` this release, and epics whose links contain `targets` this release. It fails when none exist, or when any of them is not accepted. It does not read links stored on the release itself.
- Dates: when both ends of a `depends_on` have a `YYYY-MM-DD` (a release `target_date`, or a milestone `date_or_condition` only when it parses), the dependent's date must be greater than or equal to the dependency's. Zero-padded ISO dates compare as strings. The guard checks this record's outgoing `depends_on`. Any cycle in the project's `depends_on` graph fails `no_dependency_cycle`. Cycle detection is iterative.

## DN-62: no new migration

- Kinds and links live in `fields_json` and `links_json`, plus the existing content revision tables. This order adds no migration. Schema remains 11 because work order 22 registered migration 11 (session_loops). Migrations 8, 9, 10, and 11 are unchanged.

## DN-63: epic done is evaluated, and filing checks approval

- An epic is `done` only when every task under it is done, evaluated by code on the task's acceptance. A client edit cannot set that. A proposal that sets `done: true` or `status: "done"` is refused with `epic_done_by_guard` unless the tasks already make the epic done. The read API reports `done` from that evaluation.
- The check is at filing, not a sixth guard. A task whose source is an unapproved epic is refused with `epic_not_approved`.
- Decomposition: after the gate approves an epic, the engine reads `fields.brief.tasks` as `{title, criterion}` objects and files each into `coding-task` with `part_of` pointing at the epic. The existing bare-id behavior of other file entries stays.

## DN-64: an owner proposal enters after draft

- The owner can file a project-management change from the UI cookie routes. It becomes a proposed revision that enters the workflow after the `draft` step, still runs `check` and `review`, and still needs the owner's gate. There is no save-and-approve shortcut.
- The approved revision does not change while a proposal is pending. A second proposal returns `proposal_pending`. The test reads the approved pointer before the proposal, while it is pending, and after it is approved.
- Restoring an earlier revision copies that revision's body, fields, and links into a new proposal and starts the same after-draft flow. Restore does not re-validate the copied fields, so a frozen release can be proposed again. The gate sets `frozen` or `released` again when that proposal is approved.
- The skip-draft move is one transaction. A guard failure rolls the file back. If the step after draft is a gate, no queued check step is created. If the next step is `check` with a verification entry, the required guards run and the step is left `verifying` for the challenger.

## DN-65: applies_to stays a string

- `applies_to` stays a string. `roadmap-change` lists `roadmap_phase,epic,milestone,risk,idea`. A value with no comma matches one kind exactly, as existing workflow files do. A comma-separated list matches any trimmed item. `release-prepare` and `release-run` both use `applies_to: release`.
- A reject loop returns to the check step. `E-CFG-023` forbids skipping back to draft.
- The schedule filter splits commas and does not pass the whole string as `RecordFilter.kind`.

## DN-66: release gates set fields.state

- Release gates keep `then.status: approved`. The record status stays `approved`.
- When `release-prepare` is approved, the engine sets `fields.state` to `frozen`. The last gate of `release-run` sets `fields.state` to `released`.
- A client field edit cannot set `frozen` or `released` (`pm_field_enum`). HBoard does not push tags.

## DN-69 — Planner decisions map at read time

- Question: product decisions gain `proposed`, `accepted`, and `superseded`, and an accepted decision is never edited in place. Rows the planner already wrote have `title`, `criterion`, and `cited`, and no product field. Schema version is 11. Migration 9 is `agents.memberships`. Migration 10 is `content_drift`. Migration 11 is `session_loops`.
- Choice: do not add a migration. If `fields.status` is `proposed`, `accepted`, or `superseded`, that value is the decision status. Any other `fields.status`, including a missing one, uses the record status: `approved` or `done` maps to `accepted`, and every other record status maps to `proposed`. A decision whose fields contain none of `context`, `decision`, `consequences`, `status`, and `supersedes` still passes `schema_valid`. `cited` is not treated as `cites`.
- Rejected: rewriting migration 8, 9, 10, or 11; adding migration 12 for a status column.
- Limits: the mapped status is not written back until a product approval sets `accepted` or a supersede sets `superseded`. An approved planner row with no content mirror has document status `pending` and decision status `accepted`.

## DN-70 — Critic independence stays one role

- Question: the critic must be independent of the strategist and the designer. `independent_of` is one role name. A list grammar belongs to the project-management order.
- Choice: `critic` has `independent_of: strategist`. Verification still compares the verifier's model family with the session that submitted the step. A designer draft is covered because the designer session is the submitter. The owner path stores submitter `owner`, which has no session, so that check is skipped. A named submitter with no session does not fall back to the lease owner.
- Rejected: a second `independent_of` field; listing both drafting roles; treating the critic who claims a verifying step as the submitter.
- Limits: two critics in the same family as the drafter still get `same_family`. The grammar stays a single string.

## DN-71 — product matches the five kinds only when a workflow is named

- Question: `product-change` applies to vision, persona, design, experience, and decision. Filing a decision with no workflow name must stay `ambiguous_workflow` when another workflow also applies to `decision`.
- Choice: `applies_to: product` matches those five kinds only inside `start_run` when the caller names the workflow. `file_record` auto-select stays an exact kind match. Design and experience drafts are rewritten from `strategist.draft` to `designer.draft` at start, and the pinned snapshot still says `strategist.draft`. The example `design` team is the only team that lists `product-change`.
- Rejected: changing auto-select to the product group; putting `product-change` on the product or implementation team.
- Limits: `roadmap-change` is on main and lists `roadmap_phase,epic,milestone,risk,idea`. It does not apply to `decision`. Auto-select stays an exact kind match, so an unnamed decision stays `ambiguous_workflow`. The example uses the shipped step, gate, `on_reject`, `max_loops`, `on_exhausted`, and `requires` grammar.

## DN-72 — Token export is HBoard JSON, CSS, and DTCG 2025.10

- Question: export the approved design tokens as HBoard's schema and, if the published specification can be read, as W3C Design Tokens Community Group JSON.
- Choice: `hboard tokens export --format json` writes HBoard's schema. `--format css` writes custom properties. `--format dtcg` follows Design Tokens Format Module 2025.10 (Final Community Group Report, 28 October 2025, stable, not a W3C Standard). Color, dimension, fontFamily, number, and duration tokens are the matched types. The schema is `docs/DESIGN_TOKENS.md`.
- Rejected: guessing field names from the draft that says not to implement it; adding a parser dependency; exporting a pending revision.
- Limits: the export does not emit aliases, `$extends`, `$root`, or composite shadows. Several approved designs require a revision id.

## DN-73 — A successor supersedes the old decision in the approval transaction

- Question: a change to an accepted decision is a new decision with `supersedes`. The old one becomes `superseded` when the new one is approved, and a crash must not leave one write done and the other undone.
- Choice: approval stages the proposal, sets the new revision's decision status to `accepted`, promotes the pointer, then marks the named decision `superseded`, in one engine transaction. The failpoint `decision_supersede_mid` sits after the pointer write and before the old-row write, and only when `supersedes` names another record. An epic citation resolves and is not marked superseded. The old approved revision stays readable.
- Rejected: editing the accepted row in place; a second transaction after approval; deleting the old revision.
- Limits: a missing target after the failpoint returns `reference_missing` and the transaction rolls back. A decision that supersedes itself returns before the failpoint.

## DN-74 — Document reads and token export use the approved mirror

- Question: the read API must show the current approved revision, including while a later edit is pending, and must say when that revision has drifted or been superseded.
- Choice: `GET /v1/documents` and `GET /v1/documents/{id}` are owner routes. Status is `superseded`, else `drifted` when the published digest differs from the pointer, else `pending` when there is no pointer or the run is `running` or `held`, else `current`. The body is the approved mirror when a pointer exists. History is the approved revisions with a line diff computed in process. Token export reads that mirror only.
- Rejected: returning the pending draft body as current; exporting a proposal id; a diff dependency.
- Limits: drift compares the published content revision with the pointer. No published row is not drift. This status is not the `content_drift` row from DN-55. Canon selection and injection are a later order.
## DN-93 — Canon reads the approved mirror

Canon resolves each product document's current pointer to an approved revision and checks its digest. Known drift from the engine store excludes the document and records its id in the preview. Selection works during an adapter outage. Decisions must be accepted. A supersede removes the old decision from future selections and retains its prior approved revision.

## DN-94 — Canon applies a fixed priority order

Selection visits explicit `informs` and `part_of` document links first, including approved inbound `informs` links to the item. Next come always-on vision principles and non-goals, then personas named in the item by id or name, then accepted decisions related to the epic or tags. A task's `part_of` epic links supply epic ids and parent tags for decision matching. Decision references can use `cites`, an approved `informs` link, or the existing epic citation in `supersedes`. Tags match literal strings. Each document uses its first matching priority, with document id as the tie-breaker.

## DN-95 — Canon counts whole sections against a project budget

`projects[].canon.budget_tokens` defaults to 4,000. `projects[].canon.vision_always_on` defaults to false. Each extract costs the ceiling of its trimmed UTF-8 byte length divided by four. The count covers delivered text, including JSON punctuation for structured fields. It excludes response metadata. A Markdown preamble and each ATX heading outside fenced code start separate body extracts. Each eligible structured field forms one extract, in field-name order after the body. The engine considers them in priority order, keeps those that fit, and records each skipped section with its estimated size and digest. A section larger than the remaining budget is skipped whole. A later section can use the remaining budget.

## DN-96 — A task's freeze event carries the canon snapshot

The first task claim stores the full selection in its existing freeze event in the same transaction as the bar and lease. The bar digest binds the selection when it contains extracts, drops, or drift flags. Builder claims, review claims, and task preview reuse that snapshot. Reopening clears the task bar and queues a fresh run for configured task workflows. The next claim takes a new snapshot. Already frozen legacy tasks without a canon event carry empty canon until reopened. A criterion refreeze reuses the same canon.

## DN-97 — Owner and builder preview, and authors handle changes

`GET /v1/canon/preview?task=<record-id>` allows owner credentials and builder tokens for the selected project. The owner route keeps its peer restrictions. Builder and reviewer roles read the five product kinds. A builder can leave a `note` fact on a task or epic when a decision is missing or conflicting. The strategist can read the note with `read_item` and file a decision through `product-change`.

## DN-87: Packaging installs a user-level service and never asks for sudo

- Question: the release has to start the daemon under the host service manager without a root install.
- Choice: the installer refuses uid 0 and does not call sudo. macOS uses launchd `~/Library/LaunchAgents/dev.hboard.daemon.plist` (label `dev.hboard.daemon`, RunAtLoad, KeepAlive, logs under `~/.hboard`). Linux uses systemd `systemctl --user` and `~/.config/systemd/user/hboard.service` (`ExecStart` is `hboard up --foreground`, `Restart=on-failure`, `NoNewPrivileges=yes`). The unit sets `HOME` so the daemon home stays reachable. `--project-dir` is the working directory and is refused when that directory is the daemon home (the same rule as `cwd_is_daemon_home`). `restart`, `stop`, and `enroll --all` are already on main. The installer prints them and does not implement them. If a daemon for this home is running, or the configured listen port is open, the installer does not stop it and does not load a second service.
- Rejected: a system-wide unit, `sudo`, and killing a daemon the installer did not start.
- Limits: this host runs launchd. The Linux systemd process was not started here. `systemd-analyze` is absent on this host, so that lint is skipped. The plist is linted with `plutil`.

## DN-88: The default install prefix is ~/.local

- Question: where the binary and the unit go, and what a second run may replace.
- Choice: the binary is copied to `<prefix>/bin/hboard`. The default prefix is `$HOME/.local`. `--prefix` overrides it. A second run copies the binary again. daemon.yaml, the token store, project databases, and an existing unit are not replaced unless `--force`. `--force` copies the existing unit to a `.bak` first (if that backup exists, `name.bak.<timestamp>`). The installer never writes daemon.yaml, the token store, or a database, with or without `--force`.
- Rejected: `/usr/local` as the default prefix.
- Limits: `--force` replaces the unit only. It does not refresh the daemon config.

## DN-89: Release builds are host-only and must embed the built UI

- Question: which binary a release archive contains.
- Choice: `uname -s` lowercased and `uname -m` name the archive. There is no cross target. The UI is built first. A missing `app/dist/index.html` fails the script. A placeholder embedded bundle fails the script. The proof starts `hboard up --foreground` with a temporary HOME and `listen: 127.0.0.1:0`, then requires `hboard status --json` to report `app.source` `dist`.
- Rejected: cross-compilation and shipping the placeholder page.
- Limits: the proof listens on port 0 so it does not bind 7878.

## DN-90: Artifact names and checksums

- Question: what the archive is called and how install knows it was not swapped.
- Choice: `dist-release/hboard-<version>-<os>-<arch>.tar.gz` plus `dist-release/SHA256SUMS` of that archive. The version is the hboard package version (`0.1.0`). The archive also contains an inner SHA256SUMS of its files. `bash scripts/install.sh` checks the outer sum when the archive is given, then the inner sum, and only then copies the binary or writes a unit. The scripts do not use the network and do not pipe a download to a shell. They do not tag, push, or publish. Publishing remains an owner action.
- Rejected: a network install and publishing from the script.
- Limits: the outer sum is required for a tarball. An unpacked directory is checked with its inner sum only.

## DN-98: Enroll writes the work-loop hooks

- Claude Code reads the Stop and SessionStart handlers from the enrolled role's settings. Codex discovers one user-scope `hooks.json` in `CODEX_HOME` and asks the person to review it with `/hooks`. The Codex commands check for the inherited HBoard environment before running.
- The commands find `hboard` on PATH, like the MCP shim. On Unix `exec` gives the hook the harness's parent-pid mapping. The launch line sources the existing private role environment, then supplies a positional `go`. The Claude Code line names the generated MCP JSON explicitly because the default enroll directory is below the project root.
- Enrollment merges its own handlers by command and keeps other handlers. One multi-project enrollment writes one hook configuration. The authenticated loop routes can resolve a joined session on a different hosted project from the inherited shell default. The hook still allows the harness to stop when the parent-pid file is ambiguous or missing.

## DN-99: The stuck-session inbox follows recorded no-progress stops

- The item requires a live session with a recorded `stopped/no_progress` decision. The stop event captures the step and record IDs when the session holds a lease. An inbox read checks the recorded lease owner, identity revocation, session inactivity, and progress after the stop's progress sequence.
- Stop event identity includes the progress sequence so a new episode after progress can carry its own time and lease. Earlier events can still supply an item with null step and record IDs.
- The inbox uses one SQLite projection and emits bounded evidence from identifiers, counters, and timestamps. The wire shape and lifecycle are in `docs/LOOP_UI_CONTRACT.md`.

## DN-100 — Inherit direct sources by product kind

Each `inherits` entry names one other hosted project and lists whole kinds. The allowed kinds are vision, decision, persona, design, and experience. Source names are explicit. Rules are direct, and the graph must be acyclic.

## DN-101 — An approved override replaces canon in the consuming project

An `overrides` link runs from a local product document to a document of a configured kind in a direct source. The local product-change workflow approves the link along with the revision. Canon reads the links from the approved mirror. An eligible inherited entry yields its priority to a local replacement that would otherwise be unselected.

## DN-102 — Source lookup uses the daemon's hosted stores

Each engine receives only the configured direct source stores. The lookup reads their approved mirrors and excludes drifted revisions. An unavailable source produces a preview warning. Claim stores the context in the existing freeze event, including source project, document ID, revision ID, revision digest and extract text. The consuming project can read that freeze event after it is restored on its own.

## DN-103 — Doctor warns above 64 MiB of canon snapshots per project

Doctor counts freeze events with a canon object and sums the UTF-8 bytes of those objects. It warns above 64 MiB to flag accumulated history that can increase backup size, even though each claim has a section budget.

## DN-104: A failed stuck-session read is null, and doctor checks the hook PATH

- The other inbox sections degrade on a store error and the request still returns HTTP 200, so `stuck_sessions` degrades too. It becomes JSON `null` instead of `[]`, so a client can tell "could not read" from "nothing stuck". A separate error key was not added, so the seven keys and their order stay the same. A successful read writes the same bytes as before. The `stuck_sessions_read` failpoint, built only with `--features failpoints`, injects the error before the store call.
- Doctor runs the hook PATH check once per role whose settings or Codex `hooks.json` hold the exact commands enroll writes (DN-98). It takes the first executable `hboard` in the PATH order the doctor sees, the same lookup a shell uses, and compares canonical paths with the running binary. A missing or different binary is a warning, because a different binary can be intended. The remedy names the running binary's directory in a fish `fish_add_path --move` form and a bash `export PATH=` form. Doctor writes nothing and starts nothing for this check.
- The harness checks now load roles with the configured roles library, like the `.hboard validates` check, so a role defined with `use:` is seen by both the harness comparison and the hook PATH check.

## DN-105: Doctor compares enrolled harness files with the hooks enroll writes

- Enroll merges its loop hooks (DN-98) into `<role>.settings.json`, but doctor compared that file with `claude_project_files` alone, so every enrolled Claude Code role warned that the file does not match roles.yaml, and doctor exited 1 on a correct setup. Doctor now builds the expected body the way enroll does: `claude_project_files`, then the same `with_loop_hooks` merge enroll runs. The hook JSON lives only in `grants.rs`. Doctor does not keep a copy.
- The merge is applied only when the file on disk holds the exact enrolled commands (`has_loop_hooks`). A file from an enroll before the hooks still compares without hooks. The comparison is still the whole file as text, and the `hooks` key is not ignored, so a changed grant, a changed project binding, a wrong hook command, a duplicated hook, or a hook moved to another event still warns.
- The Codex role file `<role>.toml` never held hooks, so it had no false warning. Codex hooks live in the shared `$CODEX_HOME/hooks.json`, which doctor did not compare before. When a Codex role is enrolled and that file holds the enrolled commands, doctor now checks it once per project: the file must equal itself with the enroll merge applied, which removes every form of the enrolled commands and adds one of each. The user's own hooks stay in that file, so it is compared as JSON with matcher groups in any order, and the remedy asks to remove the hboard handlers rather than the file.

## DN-106: A planning or product proposal is captured when its gate opens

- The revision a gate proposes is written to `content_proposals` when the gate opens (`capture_product_gate`, `capture_pm_gate`), bound to that approval id. Approval time approves that captured revision (`stage_product_revision`, `stage_pm_gate`). It is not rebuilt from the record, so a later record edit cannot change what the owner was shown. Without a capture (the build was refused at open), the approve path builds and binds the revision as before, so its errors are unchanged.
- `Store::staged_proposal` reads the bound revision. `TxView` forwards it. No migration: the existing `content_proposals` table already keys on the approval id (migration 13 stays free).
- `pm_diff` on a planning approval (roadmap kinds, release, milestone, risk, idea) is a line diff of the body, fields and links of the captured revision against the approved revision. A new item diffs against empty content. The text is limited to 4096 bytes; above that it is cut at a line boundary and ends `[truncated: diff is N bytes, limit 4096]`. Other approvals omit the field.
- `proposed` on `GET /v1/documents/{id}` carries `{body, fields, revision_id}` of the captured revision while the status is `pending` or `drifted` and a gate for that document is open. It is absent otherwise.
- `examples/hboard/workflows/release-initial.yaml` is an owner-drafted initial release. It runs releaser.draft, releaser.check (no `requires`), challenger.review, and the human gate, and it enters review in `planned`. The guard on `release-prepare` is unchanged.
- Not done: the `drifted` branch of `proposed` has no test. A drift fixture was not built.

## DN-107: Recipes for unattended roles live in a second constant the hook does not print

- Question: where the recipes for `claude --bg`, Desktop scheduled tasks, `/loop` and `/goal` (PL-77) live, given that PL-75 keeps one standing text for the skills and the session-start hook.
- Choice: a second constant, `ROLE_RECIPES_TEXT`, in `crates/hboard-core/src/engine/work_loop.rs`, next to `STANDING_TEXT`. The six skill copies get it before the untrusted-text heading, byte-identical, and `shipped_roles_keep_loop_defaults_and_skills_share_one_text` checks it. Every recipe names its official source URL, its read date and what it does not do. The hook does not print the recipes, so its injected text and `STANDING_TEXT` are unchanged. The field-test script `scripts/field-loop.sh` asks the owner the five unverified questions, records the answers into a new file the owner names, and refuses to overwrite a file. Its fish twin hands off to the bash script, the same pattern as `scripts/verify.fish`.
- Rejected: appending the recipes to `STANDING_TEXT`, which the hook prints on every session start and which must stay a short fixed paragraph; a generated copy in the skills from a build step, since the existing test already fails on divergence and no generator exists; writing the answers into the repository automatically, since the owner decides what is committed.
- Limits: the recipes were read from the official pages on 2026-12-03; whether the hook and role settings apply in a background session, and whether the token reaches a Desktop session, are open until the owner runs the field test. fish is not installed on the build machine, so `fish -n` was not run.

## DN-108: Landing proof binds to the configured trunk and an accepted step

With experimental tools enabled, grant landing explicitly via `land` in
the role's tool list. The record request has no trunk selector. The daemon
uses the hosted project's repository and configured trunk. It verifies
the full commit and tree IDs using read-only Git and checks the submitted
command and exit code against the pinned land entry's role. Git runs
outside the SQLite transaction. The transaction rechecks the lease before
recording, and a replay returns the stored result before running Git.

A conflict needs the same lease and accepted step. It queues a new
attempt, retains up to 2,048 characters of failure text and creates a
hold at three conflicts. Reject counts still come from verdicts. The
existing lease, step payload and event tables hold all state.

## DN-109: Questions retain owner context in the question row

Migration 13 keeps the coordinator note and captures the asking role at
ask time. The upgrade backfills roles from surviving sessions. Both
fields are optional in owner inbox projections. Record detail uses
the existing question row shape, with all four states. Role reads omit
open questions and rows from other roles.

The merged UI depends on HTTP 200 for a different-text replay to
display the first answer and reload. Keep that contract until the app
can handle an explicit conflict.

## DN-110: The aggregate reuses the per-project inbox projection

The owner-only aggregate runs the same batched projection for each
configured project, adds routing keys where needed, and sums array
lengths. A missing engine or failed inbox read yields an error slot.
The stuck-session unknown marker keeps its existing meaning. Decisions
use the owning project's existing endpoint. No migration or cache is
needed for this route.

## DN-111: Name the current session adapter attach

An owner-started harness connects through the MCP shim using `attach`.
“Session adapter” names how the session connects. “Harness” continues to name
the agent program in `Session.harness` and `max_leased_per_harness`. The
`GET /v1/agents` key is `session_adapter`, since `adapter` in
`GET /v1/settings` names the storage adapter. Every session derives its
adapter as `attach`. A trait, a migration and a configuration key are deferred
until a second adapter exists. See [PL-81](plans/11-session-adapters.md).

## DN-112: Rebuild locally with supervised restart and explicit rollback

Restart delegates to a user service manager only when the manager reports
the proved daemon PID. Detached restart is unchanged. For launchd KeepAlive,
stop explains how to unload the job instead of claiming the daemon stopped.

An all-store backup snapshots the configured project databases and existing
daemon SQLite stores without migrating them. Its manifest records the binary
commit, schema versions and hashes. Backup directory and files are owner-only.

Local rebuild proves the embedded UI before backing up and replacing the
executable by rename. It keeps five timestamped backup sets and one previous
executable. Rollback is explicit and does not restore databases. The sandbox
starts a demo in a temporary home; dry run makes no changes.

## DN-113 — Apply owner timing overrides at daemon startup

The owner can save six bounded timing values. SQLite commits the
overrides, the audit rows and the request identity together. Daemon
startup overlays saved values on the file configuration and keeps the
file baseline for reset and reporting. An unreadable database leaves
startup on the file configuration and produces a warning.

Claims created after restart use the new duration. Existing leases renew
using their granted duration. The settings view exposes saved and running
values separately so a reset can also show that a restart is pending.
See [the settings contract](SETTINGS_UI_CONTRACT.md).

## DN-114 — Preserve owner settings metadata alongside timing

The owner-only settings response includes the configured public URL and
canonical daemon-local paths used by Settings Network and Settings
Projects. Project and roles library paths are confined to the daemon
data directory. The timing entries, audit records and timing database
exclude filesystem paths, URLs and credentials.

## DN-115 — Presence history, usage counters and host details are advisory telemetry

Migrations 14 to 16 add `session_presence` (append-only session events),
`usage_hourly` (a rollup per hour, agent and tool), call and token columns
and `os`, `arch`, `harness_version` on `sessions`. The `Session` struct and
its constructors are unchanged; telemetry has its own rows and trait methods
with no-op defaults.

Presence is written at join, by the sweeper pass that already exists
(`tick`), at startup, and inside the transaction that already stamps
`last_call_at` (a `recovered` row only on a state change, one indexed read per
call). There is no timer per session. A session is up from `joined` or
`recovered` until `expired`, and an `expired` row carries the last call as the
end of the interval. At startup every session still marked up is closed at its
last call with reason `daemon_restart`, because a daemon that was down cannot
vouch for its sessions; the next call reopens. The directory read runs the same
sync, so it is correct between sweeps. Rows older than 90 days are pruned at
startup and daily, keeping each session's newest row. `left` is not emitted:
there is no leave call.

Call counts are noted in memory (fixed tool list, authenticated calls only)
and flushed by the sweeper, by the agents endpoints and at shutdown, not by a
write per call. This departs from "flushed with the existing session update":
that update runs inside the call's transaction, and the in-memory path keeps
the call path free of any added write. The cost is up to one sweeper interval
of counts lost on a kill. The rollup is hourly rather than daily so
`calls_24h` is a rolling window and not a calendar day; hour rows sum to days.

Token totals, `os`, `arch` and `harness_version` are self-reported optional
fields, size capped, integer-only for tokens, never zero-filled and never
required. Nothing about prompts, arguments, contents or addresses is stored.
See [the telemetry contract](AGENT_TELEMETRY_CONTRACT.md).

## DN-116 — Owner role text overrides live in the settings database

`PATCH /v1/roles/{name}` edits only `title` and `description`. The text is
stored per role name in `settings.db` (`role_overrides`, `role_events`), next to
the timing overrides, and is applied over the project config when roles are
displayed. Tools, reads, writes, independence and teams stay read-only: they
are an access boundary and change through the project config and a restart.
The tables are created on first write and `user_version` is unchanged, so an
older binary still opens the database. The request key table is shared with
timing writes. Display text needs no restart, so the response says
`restart_required: false`. The agents view keeps `title` and `description` as
the effective text and adds `sources`.

## DN-117 — Store record domains as memberships

Migration 17 adds `record_domains(project, record_id, domain)` and the
project/domain index. One row per membership lets a record belong to several
domains without changing the existing records table or using its team field.
SQLite enforces at least one membership. Board reads aggregate the memberships
after selecting the page.

The catalog has a single project-wide default. Projects without
a domain catalog use the built-in `default`. The migration writes `default`
and marks the migrated records for one-time assignment. On the first daemon
startup with a validated project configuration, those records get that
project's default and the markers are consumed atomically. Later edits to
the default affect new records. They preserve previous assignments.

The closed glyph list is `code`, `cycle`, `box`, `chart`, `shield`,
`server`, `globe`, `flag`, `book`, `spark`, `layers` and `tool`.
Titles, summaries and ready and done text have a 400-character cap and
exclude control characters. Credential entries are names. This step
records metadata and leaves runtime grants and token scope to later tasks.

## DN-118 — Papercuts are a record kind with a triage flow

A session reports friction in a skill or step with `report_papercut`, open to
all three roles. The report is a record of kind `papercut`, so it uses the
existing workflow, approval and Needs-you machinery. A report with no suggested
fix closes after manager triage. One with a suggested fix goes to the owner for
approval. Fields are plain text capped at 1,000 characters; severity is `low`,
`medium` or `high`. The daily cap per session is
`limits.max_papercuts_per_session_per_day` (positive integer, default 20, UTC
day). Credential-like text is refused by a prefix and shape check that lives in
the papercut module; it is a guard, not proof, and the tool description tells
the agent not to paste prompts, tool arguments, file contents or secrets. The
report takes the domains of the item the session holds, or the project default
until session domain scopes exist (PL-99).

## DN-119 — Evaluation export is owner-run JSON lines with a field allowlist

`hboard export evals --domain <name>` writes verifier rejections and owner
declines as JSON lines, with papercuts behind `--include-papercuts`. It never
writes to the database and runs no evaluator. Output keys are an allowlist
(record id, domain, title, criterion, role, step, reason, timestamps, row kind);
credential redaction is a fallback only. An unknown domain exits non-zero. A
domain defined by several projects exports each project's rows in project-name
order. `--since` is inclusive at midnight UTC.

## DN-120 — Validate the socket address in background daemon readiness logs

`hboard up` appends daemon stdout and stderr to the same log. A stderr
write can leave a JSON record on the same line as the stdout readiness
marker, so requiring a line prefix can time out and kill a daemon that
has already bound its socket. Scan for new markers outside quoted strings
and parse the next token as a socket address. The last valid match wins.
The daemon still prints the same readiness line.

## DN-121 — Filter owner lists by a single domain membership

Owner list requests accept one `domain` parameter. A record matches if it
has that membership, including records that also belong to other domains.
A repeated parameter or comma list returns 400 `invalid_domain_filter`.
An unknown name returns 404 `unknown_domain` with the catalog file to edit.
For the cross-project inbox the name can be defined in any hosted project.

The catalog endpoint projects validated configuration and uses one grouped
SQLite statement for all five counts. Grouping avoids issuing a statement
for every domain and count, and gives those counts a shared read snapshot.
The filtered record reads select memberships in SQL before pagination.

For this count, a live session serves a domain when it has an unexpired
lease on a member record. Count each live session
once per domain, using the existing inactivity interval and excluding
revoked identities.


## DN-122 — A role token grants domains and each join may narrow them

Migration 19 stores the daemon-held token authority in
`agent_domains(project, agent_id, domain)`. Enrollment and token creation
validate the requested names against the catalog and use the project default
when the owner supplies no names. During the first startup with a validated
catalog, the DN-117 assignment transaction gives each legacy token without
memberships exactly the configured default. A later catalog addition or
default change leaves that token's authority intact. Owners widen a token
explicitly by replacing it with one whose domain list they select.

At join, an omitted list takes the entire allowed set. An explicit list may
only narrow it. The daemon refuses unknown names and configured names outside
the token's authority with distinct codes. A catalog removal leaves the stored
authority visible to doctor, which warns about vanished names.

The daemon stores each successful join's effective set in
`session_domains(project, session_id, domain)`. One row per membership matches
the record and token schema and retains the scope of each join independently of
later token changes. Pre-migration sessions have no recorded scope. The agents
views show the stored sets. Claim and item permissions continue to follow the
existing rules until PL-98 applies the session scope.

## DN-123 — Item domain grants combine by union and claims require every domain

The item's allowance is the union of its domains' grants. An omitted
`grants` block leaves the role cap unfiltered for the item, including when
the only domain is the built-in `default`. An explicit grants block has empty
allowlists for its missing lists. E-CFG-077 is retired. E-CFG-072 still rejects
unknown tool categories and accepts `land`.

A session's existing role authorization caps the allowance for item tool
categories and write kinds. Refusals return `domain_grant_denied` with the
denied category or kind and the item domain names. Reads retain existing
visibility. The domain `reads` list remains catalog documentation. Tool
discovery retains the role's list, with item checks at call time.

Claim eligibility requires every item domain in the session's effective set.
Queue scans skip unmatched work. An explicit refusal returns `domain_not_held`
with the item and session domain names. A legacy session with no stored set
holds only the project's current default domain. Independence remains per item.

Read visibility is decided by D10 (DN-128): retain existing role-based reads.

## DN-124 — Keep test catalogs scoped to the behavior under test

Owner decision D7: use the built-in catalog for tests that do not exercise
domain grants. For domain-specific tests, use test-local grants limited to the
kinds and operations the test needs, and keep negative coverage with the grant
absent. Change the shipped example only for documented example flows. Its
default `code` domain grants writes to the five kinds produced by the example
product drafting workflow; the existing roles still cap those writes.

Workflow `file` entries (D6) inherit their source's domains and use the project
default only when the source has none. DN-126 defines the child-kind grant
and evidence validation rules. A refusal rolls back the transition and any
child writes.

## DN-125 — Should a claim require a write path? (Decided)

A session can hold every domain on an item and still be unable to submit it.
Consider rejecting an explicit claim, and skipping a queued claim, when the
current workflow action requires a write but the role and effective item
allowance provide no write path for that kind. Preserve read-only and
verification leases with a usable path. D11c (DN-129) defines the adopted rule and how it handles
configuration changes after claim.

## DN-130 — Domain usage buckets

Migration 20 assigns existing session totals to the UTC join date because
their per-session daily split cannot be recovered. New calls count on the UTC
call date and token snapshot differences on the UTC report date. A downward
revision is a signed correction. Workflow runs count on the creation date
against the item's stored domains; a run has no single role. Each matching
domain receives full credit.

## DN-140 — Aggregate inbox totals count the full filtered response

Each total in the owner aggregate inbox counts the items returned in that
section across all project slots after domain filtering. Empty project slots
do not contribute. A documentation excerpt that omits items must identify
the omissions if it retains the full response totals.

## DN-160 — Advisory skill identity at join

An optional `skill` object identifies a harness session with `name` (1–64 ASCII
letters, digits, underscores or hyphens) and `digest` (64 SHA-256 hexadecimal
characters, stored lowercase). Both fields are required together. An omitted
object stores no identity; null, malformed values and values matching the
papercut credential check refuse join with `invalid_skill`, without echoing the
input. The daemon does not verify the digest against any skill contents.

The owner agents API exposes `skill` on annotated sessions and `usage_by_skill`
on identities with at least one annotated session. Buckets use the exact
name/digest pair and include unannotated sessions in a null-skill bucket if one
exists. They sum the displayed sessions' lifetime calls and reported token
snapshots. They do not infer rejection attribution: that requires linking an
outcome to the session that produced the work, not the session that rejected it.
`hboard doctor` displays `name@digest` on existing live-session lines. No
permission, claim or domain decision consumes this metadata.


## DN-126 — Workflow filing inherits domains and uses their union (D8, D12)

A workflow `file` entry may create its child kind when the union of the
source's inherited domains grants that kind. A supplied evidence item
`domains` must equal the inherited domains as a set; absence is fine.
Mismatches return `invalid_domains` without creating children or transitioning.

## DN-127 — Validator reversals (D9)

Validator metrics: "rejected, then accepted unchanged" counts as a REVERSAL, a separate counter. It is neither a productive catch (do not reward noisy validators) nor a first-pass acceptance (do not hide instability). "Unchanged" = same evidence digest and same commit sha. Report a reversal rate per domain; measurement only, no automatic action.

## DN-128 — Domain membership does not filter reads (D10)

Session read visibility stays role-based. Domains filter writes and claims,
not reads. References, `after` dependencies and aggregate views span domains;
the data holds secret names only. If real per-domain confidentiality is ever
needed, use separate projects or per-domain keys, not a read filter.

## DN-129 — Claims require a usable submit or verification path (D11c)

Authoring claims require the item allowance to grant `write` and the record
kind. The existing role kind check applies only to product records.
Verification claims require the item allowance to grant `test`; the existing
pinned verifier-role check stays separate.
Read-only and other steps needing neither remain unchanged. Queue
scans and peek skip denied work without treating it as held; explicit claims
return `domain_grant_denied`. Submit and verify use the same path check and
remain authoritative if configuration changed after claim.

A pinned verifier role without `test` can still verify through direct API
dispatch even though generated tool lists hide `verify`. This is a
configuration inconsistency and a candidate for an unscheduled validation rule.

## DN-170 — Validator outcomes are read-only domain metrics

PL-109 reports recorded verification activity through the API and CLI in
30 UTC day buckets. PL-109-UI owns displaying those metrics after PL-109
merges. Role classes are not required: the recorded action identifies the
validator. Item domain credit follows DN-130, with the project default for
items without stored domains. Owner contradiction means a recorded owner
approval decline after a verification acceptance on the same item, and is
counted on the decline date.

## DN-171 — Unchanged acceptance is a reversal, not a catch

D9 counts a rejection followed by acceptance on the same step as a reversal
only when both submitted evidence and commit remained unchanged. Observed
changes make it a productive catch; neither is a first-pass acceptance.
The outcome belongs to the rejection date; the reversal rate uses all
rejections as its denominator. Record a sanitized evidence fingerprint in
the same transaction as each new submission. Historical events without
fingerprints can show a changed commit but cannot prove unchanged evidence.
Pre-existing verdicts still count, including in the rejection denominator.
An unchanged commit with missing fingerprints leaves the retry unclassified.
For example, one standalone acceptance and one rejection followed by acceptance
on an unchanged legacy commit yield three verdicts, one first-pass acceptance,
zero reversals and zero productive catches. New fingerprints are stored in
the existing submission event payload. The database opens as-is, with no
migration or backfill. Nothing acts on these measurements.

## DN-172 — Goals and memory use product revisions

Goals have a title and free-form body, which can include measures. Memory
notes use the same shape. Both use the project default when domains are
omitted and can belong to several domains. A project can explicitly add
a shared domain for notes. Domain definitions continue to come from the
configured catalog, which keeps administration on the existing path.
These choices reuse the existing workflow,
approval and storage without a migration or external metrics service.

## DN-173 — Serve memory from approved revisions within the item's domains

A session must hold all domains of a goal or memory record. Approved memory
is selected locally when all its domains are also on the task or epic, so
the same frozen context can serve an executor and a validator. Sections
use the existing canon budget and stable order, after the product priorities.
Builder-token previews omit memory because they carry no narrowed session.
Record and document reads use the approved revision during a pending
edit. The approval inbox retains the decision hash and workflow metadata
without serving the draft. The board export uses the approved projection,
and the evaluation export excludes memory because it reports rejected work.
The example grants the new kinds at domain level
and leaves role grants to explicit project configuration.

## DN-174 — Classify roles without consolidating authority

Role IDs remain authorization identities. Optional `class` is metadata for
display and for later skill selection and metrics consumers. Existing skill
bindings, grants, and independence rules are unchanged. PL-97b would need
per-skill caps before consolidating authorities.

## DN-175 — Classify mixed-purpose shipped roles by their primary work

Planner is a manager: its writes are specification rows, roadmap phases and
decisions used to plan work. Releaser is a manager: its only write kind is
`release`, assembling finished work for approval; running a checklist does
not confer independent verification. Roadmapper and strategist remain
managers even though they author planning and strategy records. Roles with
independence requirements remain validators.

## DN-176 — Role classification is optional (D13)

A role without `class` is valid and unclassified. An unknown class is rejected
with E-CFG-078. Doctor reports unclassified roles through its existing warning
channel. The guard test requires every role in both shipped configurations to
have a class.

## DN-177 — Keep memory draft fingerprints out of external events

The owner event feed and project export omit submission evidence digests
for memory. A digest can confirm guesses about short private evidence.
Keep the stored digest for validator metrics and apply the redaction on read
so events written before this change are covered too.

## DN-178 — Preview only the memory draft bound to an open owner approval

The owner can explicitly preview the staged revision by approval ID. The
inbox, ordinary document reads and history keep their approved-only or
redacted projections. A denied, closed, withdrawn or unrelated approval
does not provide draft content. Withdrawal does not revoke a previously
published revision.

## DN-179 — The frozen workflow bar is internal for memory

The workflow bar may fingerprint an unpublished title. Omit it from memory
record projections, verdict exports and external freeze events, including
events written before this change. Preserve the digest of the published
revision on document reads.

## DN-180 — Runner credentials reuse hashed enrollment

The reserved `runner` credential uses existing token hashes, revocation and
domain memberships. It does not enroll a working session or grant board tools.

## DN-181 — Missing session attributes follow join

The absent harness is empty, as at join. An absent model family uses join's
model resolution with the omitted model; `unknown_model` is preserved when
that configuration cannot infer a family.

## DN-182 — Count explicit claims independently

The queue evaluates each candidate against a fresh session. Resource capacity
is evaluated independently for each candidate; counting a candidate does not
consume capacity for the next one. An untargeted claim stops on `same_family`
rather than moving to the next record; that behavior is unchanged.

## DN-183 — Queue versions do not expose step identifiers

The transport emits the count and an opaque digest of eligible step IDs. The
identifiers themselves never appear in the response.

## DN-184 — Bound long waits

Cap waits at 60 seconds and 32 concurrent pending requests. Use daemon
notifications and a timed recheck for changes made outside the daemon.

## DN-185 — Link boundary

A sibling executable in the same crate owns the runner module. The daemon executable only knows the subcommand dispatch; a symbol test checks for the runner module in the sibling and its absence in the daemon executable.

## DN-186 — Count-only queue

Inject counts with a long-poll duration. The HTTP client is PL-114; the runner never claims, submits, approves, or writes content on the board.

## DN-187 — Owner configuration

Keep configuration and stop marker under the owner home; accept credential references by environment name only. Bootstrap text is a fixed template populated from the declared role key.

## DN-188 — Per-role guardrails

Serialize start and observation, retain the live session until terminal status, count attempts by UTC day, and use an injected clock for cooldown and the failure breaker. The owner lock prevents overlapping runner processes; restart reconciliation is not part of this skeleton.

## DN-189 — Journal

Journal only sanitized lifecycle reasons locally. Sending lifecycle events to the daemon is a possible PL-86 follow-up and would require a separately designed surface.

## DN-190 — Separate runner queue credentials from adapter credentials

The owner config requires `queue: {url: ..., token_env: ...}`. The URL is the
daemon origin and `token_env` names the environment variable containing the
runner token. Adapter URLs and secret references remain independent. Every
role mapping explicitly supplies `model_family` (DN-181).

## DN-191 — One endpoint, one cursor per role

Use the existing reqwest client and Tokio runtime. Only GET the queue route;
disable redirects and implicit proxies. Carry the last opaque version across
transport failures: an identical snapshot, including after daemon restart,
does not authorize another start. A changed snapshot can signal work.

## DN-192 — Bound failure retries and stop on refusal

Bound connection setup to three seconds and the full request to the server
wait plus five seconds. Retry transient errors after 1, 2, 4, … seconds, capped
at 30. A permanent refusal stops only the affected role and journals a stable
code, without recording response text or credentials.

## DN-193 — CLI validation does not drive sessions

`hboard runner` validates each configured role with one non-waiting queue
request and prints only its project/role label and count.

## DN-195 — Owner billing declaration

Require `api_key`, `subscription`, or `local` for every instance. Local execution adds no billing restriction and remains visible in doctor.

## DN-196 — Claude subscription opt-in

Refuse unattended Claude on a subscription unless the role opts in. The refusal points to the unresolved terms issue and leaves the decision to the owner.

## DN-197 — Unverified adapter acknowledgement

Maintain one registry: OpenCode until PL-94 and T3 until PL-112. Require explicit acknowledgement per unattended role independently of billing.

## DN-198 — Guard credential boundary

Use owner declarations and validated environment-variable names only. Do not resolve secrets in the guard or send them in health probes.

## DN-199 — Runner doctor process boundary

Probe health without starting sessions, compare reported versions to declared pins, and report billing and role limits in the runner. The daemon CLI consumes the sibling executable's structured report without linking runner code.

## DN-200 — OpenCode wire contract

Use the runner executable's existing reqwest and Tokio stack, with classic
route names in one module. Accept only server version 1.19.6. An upgrade
needs the PL-87 probe before the pin changes.

## DN-201 — OpenCode process and credentials

One adapter owns one server in a dedicated directory. Bind IPv4 loopback,
send Basic auth on every request, and disable proxy and redirect handling.
The child receives a password (derived from the agent token and the port
after PL-117, see DN-257) and the HBoard credentials in its
environment only. Do not forward process output or HTTP response bodies
to the runner journal. The same-user process environment remains visible.

## DN-202 — Rendered rules and permission requests

Write an instance configuration atomically with ordered allow/deny rules
and environment placeholders for MCP. Default to deny except for
`hboard_*`. Check pending requests while observing the session, reject
each through OpenCode, and record a fixed label without request details.
PL-90 owns rendering the effective grants.

## DN-220 — Render exact tool names

Start with `*` denied, then allow exact MCP tool names in catalog order. The
floor is every tool the daemon grants to all roles (gates `All` and `Loop`:
`join`, `claim_next`, `heartbeat`, `peek_work`, `wait_for_work`, reading,
listing, facts, questions). The writer runs before OpenCode starts, so it
cannot wait for a `join` result, and an agent without these tools cannot work
the queue at all. Role-gated tools (`write`, `test`, `coordinate`, product)
are added only when the daemon's role listing names them. The daemon still
checks every call, so the floor adds no local power. No wildcard MCP allowance
or permission action `ask` is generated. (Review correction: the first version
allowed only two read tools in the floor.)

## DN-221 — Use the daemon's role tool listing

The renderer consumes `join.granted_tools`, which comes from `EngineConfig.role_tools`
and the same `board_tools_for` mapping used by generated grants. It does not infer
permissions from role names. The ordered result goes into the existing writer
through its settings rules.

## DN-222 — The listing is not a domain-effective snapshot

Join's tool listing is unchanged by session domain scope. It includes no
effective per-item write kinds or category allowance. Exact role-gated MCP rules
therefore only expose the daemon's role-level surface; daemon calls and claims
remain authoritative for item and session grants (D11c). No local tools, shell
commands, or domain-specific MCP servers are inferred from the listing.

## DN-223 — Bootstrap and profile data remain separate

The writer runs before OpenCode starts. No prelaunch role snapshot, session
bootstrap, or required-credential profile is wired into the adapter at this
base. A caller without a role listing gets the floor of DN-220, which lets the
agent join and work the loop but not submit, verify, coordinate or propose.
The runner can compute the listing before launch from
`<role-worktree>/.hboard/roles.yaml` (it already reads this file, E-RUN-007);
that wiring belongs to PL-121. The HBoard MCP environment keeps only the two
existing environment references.

The runner can compute the listing before launch from the working directory's `.hboard/roles.yaml`

The runner can compute the listing before launch from the project's `.hboard/roles.yaml`
(it already reads it, E-RUN-007); that wiring belongs to PL-91. The HBoard MCP
environment keeps only the two existing environment references.

## DN-224 — Verify the bytes and the grant direction

Golden cases compare the complete writer output including order and MCP
configuration. Removing a tool grant cannot increase the set of allows;
input order has no effect, and a synthetic token must not appear in the file.

## DN-203 — Session recovery and its limits

Retain an idle session in memory for the next eligible batch. After
event-stream EOF, reconnect and reconcile against the session status
and messages; EOF alone is not terminal. On runner restart, adopt the
single matching OpenCode session in the dedicated directory without
replaying a prompt. Refuse ambiguous matches. Without evidence of a
completed or active turn, wait for a human rather than replaying it.
PL-117 owns durable runner start intents, lease-aware recovery and
process ownership across runner crashes. Adapter recovery alone is not
permission to enable unattended paid work.

## DN-210 — Explicit drive command

Only `hboard runner run` drives sessions. Bare `hboard runner` remains a
read-only count check (DN-193); daemon code links neither worker nor adapter.

## DN-211 — Independent role workers

Hold one owner lock, run one worker and queue cursor per role, and share
the stop flag. A permanent queue refusal ends only that role, even when
it is busy or capped. The runner never claims; the agent joins via MCP.

## DN-212 — Re-offer after the role's own attempt (PL-118)

After this role's own session ends, or its start fails, a fresh queue read
with count at least one can offer work even if its version is unchanged.
Cooldown, the UTC daily cap and the failure breaker still apply. Without
a prior attempt by that role, an unchanged version does not offer work
(including across a daemon restart with the runner's cursor intact).

## DN-213 — Registry and secret references

Resolve `kind` after validating configuration. OpenCode uses one local
server per dedicated role directory; its enrolled MCP token comes from
`secret_env` and must differ from the queue credential. Neither value is
put in a file, an argument or a journal. The instance URL remains the
doctor's probe target; the spawned server chooses a local port.

## DN-214 — Observe and stop

Observe sessions on bounded polling cycles. A human wait or failed
observation does not end a session or authorize a new one. On shutdown
request interruption, then stop, and seek terminal confirmation within
the confirmation window, subject to the adapter's own request deadlines.

## DN-215 — Process-local limits

Do not persist counters or runner session intents in this change. PL-117
owns runner restart reconciliation; the adapter's own recovery remains
as in DN-203.


## DN-225 — Ship both executables

PL-115 explicitly builds both `hboard` targets. The archive puts `hboard` and `hboard-runner` together in `bin/`, both mode 0755. The inner manifest seals both; the outer manifest seals the complete archive.

## DN-226 — Verify build identity before updates

`hboard-runner --version` uses the daemon's version metadata and exits before reading owner config. Install verifies the checksummed pair before replacing either executable. The daemon remains the only supervised service; its launchd label is unchanged.

## DN-227 — Leave owner files in place

Uninstall removes the two installed executables and the existing daemon service definition. It does not remove `~/.hboard`, its runner configuration, or unrelated prefix files.

## DN-228 — Rebuild and restore the pair

Rebuild stages both executables, checks their identity, and keeps a complete previous pair for rollback before restarting the daemon. A daemon-only installation has no pair to roll back to.

## DN-229 — Port-free packaging checks

The static checks cover script references, archive contents, modes and manifest tamper detection without starting the daemon. `n7_packaging` assertions compile but are not run; `scripts/verify.sh` is also not run because port 7878 belongs to the owner's daemon.

## DN-240 — OpenCode admission follows queue offers

The runner constructs adapters without children. A positive queue offer
reserves a slot from the shared runner-wide pool (default two) before
counting a start. The lease lasts through child reaping, including failed
startup. The OpenCode worker wrapper turns E-RUN-090 into a deferral before
the generic role loop counts a start or failure. Deferred roles recheck
even unchanged queue offers because the initial poll advanced the cursor.

## DN-241 — Warm without a model turn

After health and version checks, `GET /config` loads directory configuration
without retaining or logging its response. `GET /mcp` must then report
`hboard` connected before session creation or prompting.

## DN-242 — Idle and active sessions are distinct

An idle timeout defaults to 60 seconds with a five-second minimum. A live
session, including one waiting for human input, cannot expire. Idle stop
uses the adapter's stop operation; even if abort fails, the child is
terminated and reaped. The in-memory idle session ID survives an idle stop
so the next eligible turn can reuse it without running crash recovery.

## DN-243 — Sample only resident memory

The journal records the server PID and numeric RSS in KiB at most once
every 30 seconds. The first sample is due at 30 seconds or just before an
earlier idle stop. Sampling reads only the server process (not descendants)
and uses no inherited environment or command-line fields.

## DN-244 — Lifecycle settings and injected time

The worker setup in `drive.rs` shares one policy across all OpenCode
instances and calls the wrapper for its tick, maintenance and shutdown
adapter access. The wrapper leaves generic role limits unchanged. The
policy validates `HBOARD_OPENCODE_IDLE_SECONDS` (5–86400) and
`HBOARD_OPENCODE_MAX_SERVERS` (1–64). Production deadlines use monotonic
time; lifecycle tests inject it independently of transport timeouts.

## DN-230 — Use the declared role for OpenCode permissions

Runner validation and launch use `board_tools_for` on the working directory's
`.hboard/roles.yaml`. The renderer preserves the DN-220 floor; local rules
cannot override daemon authorization. Missing or invalid role declarations
fail closed with E-RUN-007.

## DN-231 — Replace stale adapter rules between sessions

Re-read the role before the runner can start another session. If the grant
list changes, replace the idle adapter so the next server reads the new rules.
Do not interrupt an active session to refresh its rules.

## DN-232 — One domain declaration per mapping

An adapter instance may declare a nonempty `domains` list. A mapping using
that instance cannot also declare a nonempty legacy queue domain list.
Absent instance domains preserve legacy queue behavior.

## DN-233 — Check the agent scope on the existing queue request

For explicitly scoped OpenCode instances, check the agent credential on the
first eligible queue poll, even when the queue is empty, without a second
request. The existing runner bearer still authorizes the poll. The daemon
checks the agent credential against the requested project, role and domains
and acknowledges the check. The secondary credential is a sensitive HTTP
header, never a URL parameter, config value, argument or journal entry.

## DN-234 — Do not start without forwarding a validated narrowing

E-RUN-071 rejects an unverified scope. After acknowledgement, OpenCode forwards
the declared narrowing (DN-245); the earlier E-RUN-072 refusal is retired.

## DN-235 — OpenCode doctor executable and version

Resolve the first executable `opencode` on the runner owner's PATH and report
the selected path, not the environment. Run only `--version`, with a two-second
deadline, bounded stdout and no inherited environment other than PATH. Report
the comparison against the adapter's exact pin, not raw child output.

## DN-236 — OpenCode doctor billing

Reuse `Instance::billing_mode` and the existing role validation guard (DN-195
through DN-198). Keep their existing refusal codes. Never resolve a billing
credential in doctor.

## DN-237 — OpenCode config dry-run interface

The writer and doctor share the same pure ordered renderer (DN-246).

## DN-238 — OpenCode health discovery interface

Doctor discovers the spawned loopback server via DN-247 and expects an
unauthenticated 401 (DN-248). It does not use the configured adapter URL.

## DN-245 — Forward only explicit instance domains

Set `HBOARD_DOMAINS` to the comma-separated instance list in OpenCode's
environment. In its `hboard` MCP entry, add only `{env:HBOARD_DOMAINS}`.
When no instance list is declared, remove any inherited variable and omit the
MCP entry; legacy mapping domains are still used for queue filtering.

## DN-246 — Validate the exact ordered configuration in doctor

The pure `render_config` returns the bytes the writer persists. Doctor uses
the mapped role from the real `.hboard/roles.yaml` with a synthetic credential,
then verifies ordering, explicit allow/deny actions and token interpolation.
Invalid renders fail with E-RUN-083; no config file is written.

## DN-247 — Publish owner-only server state

The runner atomically renames a mode-0600 file to
`opencode.<instance>.<project>.<role>.json` in its runner directory. The JSON
object contains exactly `pid` (positive integer), `port` (loopback TCP port),
`started_at` (Unix seconds), and `version` (adapter's OpenCode version pin).
The mapping suffix disambiguates reuse of an adapter name. Publication failure
is E-RUN-073. Normal teardown removes the file after reaping the child.

## DN-248 — Test whether loopback health requires credentials

Doctor sends a direct `GET /global/health` with no credentials, proxy or
redirects. HTTP 401 passes; success without credentials fails with E-RUN-087.
Errors distinguish invalid state (E-RUN-084), stale PID (E-RUN-085, warning),
unreachable health (E-RUN-086), and unexpected status (E-RUN-088).

## DN-249 — Discovery is not restart recovery

The file is informational; an absent file means no discovered server. A
stale file is reported, not repaired by doctor. It contains neither an
OpenCode password nor any HBoard token and cannot be used to resume a session.

## DN-250 — Private runner runtime

Runner runtime data lives in `~/.hboard/runner/` (0700). The configuration
and owner lock stay in `~/.hboard/`. Doctor warns about the old flat OpenCode
state without using it. The daemon does not read runner runtime files.

## DN-251 — Commit accounting with the start intent

Store per-role quota and breaker state in the same versioned atomic record
as the start intent. This avoids charging twice, or launching uncharged,
after a crash between separate writes. The day is the Unix timestamp divided
by 86400 (UTC). An unreadable record is not a fresh quota.

## DN-252 — Reconcile against adapter state

A `starting` intent is charged already and imposes the role's cooldown.
The runner credential exposes counts, not leases. Reconciliation therefore
uses the adapter's listed session, not a purported daemon lease lookup.
Adoption does not create a session or send a prompt. The loopback password
is derived from the agent credential and port, and never written to disk.

## DN-253 — No signals to an adopted PID

Compare the executable and process start time (two-second tolerance) before
trying authenticated adoption. Never signal an adopted PID: this avoids a
PID reuse race between the check and the signal. Clean stop aborts an
adopted session through its authenticated API; the process record remains
available for subsequent adoption.

## DN-254 — Fence an unpublished server launch

Before spawning OpenCode, write a private `.launching` marker. Remove it
only once the process identity and state are published, or the child has
been reaped. After a crash, a fence without a state record defers only that
role: its cooldown still applies, but automatic launch cannot safely
establish that no server survived. Other configured roles may proceed.

## DN-255 — Signal the runner directly

On Unix, `hboard runner run` replaces the front-end process with the
runner. Signalling the command's PID cannot leave a hidden runner child
holding the owner lock. This does not change `runner stop` or doctor.

## DN-256 — Disambiguate shared adapter names

The first project using an instance/role pair owns the flat
`intents/<instance>.<role>.json` record; a private `.project` sidecar
remembers its name. Other projects using the same pair get a
project-qualified record. Removing a mapping does not reassign the
original project's quota.

## DN-257 — Derived loopback password (review ruling, PL-117)

The OpenCode loopback password is `sha256("hboard/opencode/local-auth/v1" ||
0x00 || port || agent token)` in hex, never written to disk, so that a
restarted runner can authenticate to a server it adopts (DN-252). This replaces
the random password of DN-201 and is accepted for these reasons: the token is
a random secret that the child already holds in its environment, so anyone who
can derive the password can already act as the agent through the daemon and
read the same-user environment (DN-201); the port is not secret and the hash
is one way, so the password does not reveal the token; the server listens on
loopback only and every request still needs it. Conditions: the derivation
stays in one function with its domain prefix; no log, journal, state file or
diagnostic ever carries it (canary tests cover this); a token rotation changes
the password, so a server adopted across a rotation cannot be authenticated
(PL-123).

## DN-258 — Recovery limits (PL-117, updated by PL-123)

PL-123 closes the unattended duplicate-launch paths for an obsolete
loopback password and an identifiable unpublished survivor. Remaining
limit: discovery only sees same-user processes that still look like
OpenCode, in the original working directory, with visible process and
socket information. A visible but ambiguous candidate or failed inspection
leaves the role deferred. See DN-259 through DN-262.

## DN-259 — One recovery identity check before signalling

Require the OpenCode executable name, start time within two seconds of the
observed or recorded start, a 401 from the unauthenticated loopback health
route, and `lsof` evidence that this PID listens on that exact IPv4 loopback
port. Use macOS `ps -c` for the kernel's executable name and look for `lsof`
only in the system binary directories. Disable redirects and proxies. If
the check or its tooling fails, do not send a signal. A 401 alone cannot
prove socket ownership.

## DN-260 — Bounded obsolete-password stop

When the authenticated session-list request returns 401 on a confirmed
endpoint, repeat the identity check, send TERM once, and wait up to five
seconds for exit. Do not escalate. Record the stopped intent with reason
`obsolete_password` and remove runtime state before allowing the role to
start again. Persist the intent first so a crash after state cleanup does
not present the previous intent as a live session. Other HTTP failures defer
recovery; they do not justify stopping the process. This is a narrow exception
to DN-253, not a change to ordinary adopted-session shutdown.

## DN-261 — Discover survivors behind a launch fence

Scan same-user OpenCode processes, comparing cwd with the canonical
instance directory and process start with the fence modification time.
The clock is second-granularity, so a launch in the same recorded second
can qualify; a near-boundary process observed before the fence is ambiguous.
With zero candidates remove the marker; with more than one, inspection
failure, or an unverified endpoint, keep it and defer the role. A unique
candidate must own a single IPv4 loopback listening endpoint and still be
in the same directory at the final identity check. Record the stopped intent with reason
`unpublished_server` before clearing the fence. This supersedes DN-254's blanket
deferral. An executable that renamed itself, a changed cwd, or a process
hidden by the platform can evade discovery; the scan is not a process
supervisor.

## DN-262 — Residual PID race on macOS

Process identity is read through `ps`; the kernel's signal target is still
a numeric PID. macOS does not provide Linux pidfds. Check the socket and
then refresh process identity directly before issuing TERM, with no network
operation between the final process read and the signal. PID reuse in
that residual interval cannot be excluded. Inspection and stop failures
never trigger a replacement launch in the same recovery attempt.

## DN-263 — Use OAuth credentials for T3 MCP control

Qualify the loopback pairing-to-OAuth exchange for PL-84; never substitute
a host session bearer. Start with read-only scope for diagnostics and use
Supervised operate access for control probes. Tool visibility is not an
authorization check. Pin the tested T3 build and track negotiated MCP
protocol separately. Treat the advertised 30-day lifetime as a renewal
constraint, not proof of expiration or automatic renewal.

## DN-264 — Keep live T3 behavior as an acceptance gate

Do not treat schema discovery or a missing-thread response as proof of
interrupt/stop, or infer approval behavior from the Supervised consent mode.
Require an isolated, authenticated Cursor provider to verify approval and
timeout, state transitions, restart recovery, and a valid HBoard agent
token round trip without leakage. See [PL-119](notes/PL-119-t3-code-3.md).

## DN-265 — Distinguish Cursor SDK setup from T3 OAuth and restart readback

The tested Cursor driver needs a Grok Build sign-in or a configured Cursor
API key even when enabled in a disposable T3 base using the real HOME.
Surface that setup error independently of MCP reachability. A failed
thread remained readable after a same-endpoint restart, and revoking the
OAuth bearer made subsequent initialization return `401`. Neither result
demonstrates in-flight recovery or delivery of an HBoard token to the harness.

## DN-266 — Keep T3 pairing and OAuth material out of runner state

Resolve the pairing credential by environment variable name. Exchange it
over an explicit IPv4 loopback endpoint with S256 and state verification,
without using a proxy or following redirects. Keep the bearer in memory
only, and stop using it at the earlier of its advertised expiry and a
15-minute local deadline. The local deadline does not shorten the bearer
lifetime at the server. Do not retry pairing, reuse a host bearer, or
persist a token to recover a session.

The fake server exercises separate build and protocol refusals. Its
`serverInfo.version` is a fixture contract, not evidence that the pinned
T3 server advertises its build there. Verify the source of the server
build in PL-112 before relying on it for live driving.

## DN-267 — Keep T3 doctor preflight free of credential issuance

Check the configured build pin, loopback origin, target and pairing
environment locally. Do not treat the configured pin as the observed
server build, or `t3 status` as proof of connectivity. The documented
OAuth exchange registers a client and issues a bearer that survives
server restart; revocation is another write. The documented MCP build
and protocol probe uses `initialize`, which can allocate a session.
Until a read-only contract is available, report these checks as unverified
and do not fall back to unauthenticated health or a host session bearer.

## DN-268 — Keep PL-112 blocked on the live T3 build field

Live MCP initialization returned `0.1.14-nightly.20261205.5748`, while
the runner requires `v0.1.14-nightly.20261205.5748`. Do not bypass the pin
or count the probe as a live adapter run. Resolve the wire-format mismatch
under a separate implementation task and re-run phase A before any restart
or PL-113 qualification. See [PL-112](notes/PL-112-t3-run.md).


## DN-269 — Accept one optional leading `v` on the T3 build pin

Use the unprefixed build observed by PL-112 as the canonical pin. Apply
one comparison to MCP `serverInfo.version` and the configured pin in drive
and doctor: strip at most one lowercase leading `v`, then require exact
string equality. This preserves existing prefixed configuration without
accepting different dates, build numbers, or other spelling changes.
Keep the MCP protocol pin separate and omit rejected values from diagnostics.
DN-268 records the original failure; re-run PL-112 phase A before a restart
or PL-113 qualification. The wire value is not independent binary provenance.

## DN-270 — Verify runner-issued OAuth revocation before live qualification

The PL-112 rerun built the DN-269 fix but did not pair. The runner does
not revoke its private OAuth bearer or verify that the same bearer gets
`401`, even on an initialization failure after token exchange. The local
deadline does not revoke the server credential. Qualify an in-memory
revoke-and-verify path before another live runner attempt under this
cleanup requirement; do not log or persist the bearer to enable the check.
See the [run report](notes/PL-112-t3-run.md).

## DN-271 — Revoke the runner bearer and verify with the same credential

After exchange, own cleanup for the lifetime of the in-memory bearer,
including failed grant validation and MCP initialization. On normal
shutdown, Unix SIGTERM/SIGINT, or the earlier of advertised expiry and
the 15-minute local deadline, send one form-encoded
`POST /oauth/mcp/revoke` with `token` and `token_type_hint=access_token`.
Then send one MCP `initialize` with the same bearer and no session ID,
as documented in [PL-119](notes/PL-119-t3-code-3.md). Only HTTP `401`
verifies refusal. This probe does not send an initialized notification
or invoke a tool. Neither request is retried and each has a one-second
timeout. Failure emits only `E-RUN-136` and preserves the runner result.
No bearer obtained means no cleanup attempt.

SIGKILL and abrupt process loss cannot run cleanup; the token may remain
valid until server expiry (advertised as 30 days). See PL-113 for manual
revocation by the owner. Fake-server checks do not replace the live
qualification gate.

## DN-272 — Keep PL-112 blocked on the authorized Cursor model option

Phase A rerun 2 built `ae0e0ce7` but did not pair or launch. The runner's
T3 target accepts a provider and model, but cannot specify `reasoning=low`
as used by PL-119c and required at the time by the operator's prompt, not
by the owner. Neither an unverified
default nor an out-of-band CLI launch establishes qualification of the
runner under that scope. Before another paid attempt, establish the exact
effective option without launching a paid turn, or add explicit option
support as a separately authorized code change. See the
[run report](notes/PL-112-t3-run.md). PL-113 remains blocked.

## DN-273 — Lift the operator's Cursor model-option constraint

Phase A rerun 3 may send up to five trivial paid turns through the
runner's `cursor/gpt-6.2-sol` selection with T3's default model options.
The effective default reasoning level is not established. Model-option
passthrough is future backlog; no runner change is needed for this rerun.
Check usage after the first turn. This decision does not authorize a restart.

## DN-274 — T3 idle handling blocks the PL-112 idle/re-prompt gate

At `48199f59`, the T3 adapter maps both `running` and `idle` to
`Status::Working` and has no same-thread prompt path. Its duration limit
requests interruption but does not itself mark the session terminal.
These remain source findings, not live idle or limit outcomes. Rerun 3
initially stopped before pairing, then continued under DN-275. PL-113
remains blocked; qualifying the
requested idle/re-prompt workflow requires a separately authorized fix.

## DN-275 — Live T3 dispatch verified; tracking and MCP delivery blocked

The runner dispatched one Cursor turn after pairing and initialization.
Live T3 issued an `mcp:launch:<hash>` thread ID, which the runner's UUID
validator rejected (`E-RUN-132`), leaving no tracked live session.
Cursor saw the project MCP config as a file but had no HBoard tools.
The step stayed queued without a lease. Do not schedule restart
qualification using this fixture. See the [run report](notes/PL-112-t3-run.md).

## DN-276 — Track T3 turns with strict thread IDs and terminal states

Accept exactly `mcp:<uuid>` or `mcp:launch:<64 lowercase hex digits>`.
`preparing`, `starting`, and `running` are working; `waiting` requires
human action; `idle` and `completed` end the turn successfully; `error`
and `failed` end it unsuccessfully. An unrecognized or missing status is
an observation error, not evidence that the thread ended. Under DN-212,
subsequent work launches a new thread instead of re-prompting.

## DN-277 — End duration-limited T3 sessions locally

At the configured duration limit (or the earlier local OAuth cutoff),
request an interrupt and end the runner session with `E-RUN-137` even
if the request fails. An acknowledgement is not proof of stop (DN-264).
Do not count this as stopped or reuse the thread.

## DN-278 — Log confirmed T3 revocation once per token

After revocation succeeds and one same-bearer probe returns HTTP `401`,
log only `T3 OAuth revocation confirmed`. Otherwise retain `E-RUN-136`;
neither result changes the runner's original exit result.

These changes are exercised against the fake server only. They do not
qualify live MCP tool delivery, interruption, or restart recovery.

## DN-280 — Recommended: deliver HBoard MCP without widening Cursor access

The pinned T3 Cursor driver excludes project settings in the runner’s
`approval-required` mode. The local SDK skips file-based MCP approval checks
for enabled sources; writing a project grant would not restore an excluded
source. Prefer a supported turn-scoped inline server path that preserves the
runner’s policy. The pinned launch mapping does not establish such an input.
If needed, qualify a user-level entry in an isolated profile under separate
authorization; do not change the owner’s global config or switch the rerun
to `full-access` as a workaround. Keep literal credentials out of MCP config
and verify actual tool use and credential cleanup before PL-113. See
[PL-128](notes/PL-128-t3-cursor-mcp-delivery.md) for static evidence and limits.

## DN-281 — Recommended: stage Cursor inline MCP in a disposable T3 project

The pinned T3 settings service can register an MCP server for one project,
and Cursor receives it through session tools on send, independently of
the Cursor project-config gate. Keep the runner and target thread in
`approval-required`. The MCP writer needs separate full-access/default
authority; do not extend the runner's scope. Prefer a private file read
by the stdio launcher over a literal token in T3 state or arguments.
Remove the project override and revoke the credential after qualification.
No configuration was changed and PL-112/PL-113 remain unqualified. See
[PL-129](notes/PL-129-t3-mcp-registration.md) for the code path and limits.

## DN-283 — Keep operator credentials separate from the runner

Phase A rerun 4 stopped before the first live write. A disposable
project override does not remove the writer's full-access requirement.
Bind each write and its readback to a distinct short-lived operator
credential; revoke it immediately and verify `401` on that credential.
Leave the runner supervised and the existing client ceiling unchanged.
See [run evidence](notes/PL-112-t3-run.md).

## DN-284 — Fresh MCP OAuth client did not clear the writer gate

Live consent returned HTTP `400` for `full-access` with the two
orchestration scopes. The unused pairing code was revoked; no bearer
was minted and no project MCP settings were changed. The response did
not identify a specific additional scope, so the run stopped without
broadening permissions. See [run evidence](notes/PL-112-t3-run.md).

## DN-285 — Separate full-access consent from runner permissions

The pinned OAuth profile requires `settings:write` and `source-control:write`
in addition to both orchestration scopes. The refused code lacked both.
Do not broaden the runner or fixture. A four-scope writer would still have
environment-wide authority, not a project- or MCP-only grant.
See [PL-131](notes/PL-131-t3-fullaccess-scope.md).

## DN-286 — Prefer owner-local staging for PL-112

Stage one uniquely named project override with a private env-file path,
verify the exact entry, then remove it after the fixture ends. Prefer this
over issuing a separate full-access bearer. This is a static recommendation,
not authorization or evidence of live tool delivery; PL-113 remains blocked.

## DN-282 — Private MCP shim credential files

`hboard mcp --env-file <path>` reads only `HBOARD_TOKEN` (required),
`HBOARD_URL`, and `HBOARD_PROJECT` from an absolute path. The file must be
regular, not a final-component symlink, owned by the effective user, and
mode 0600; its containing directory must have the same owner and mode 0700.
The shim parses assignments without sourcing the file, rejects an inherited
`HBOARD_TOKEN`, and does not autostart a daemon in file mode. The URL still
defaults to the standard loopback endpoint. Without the flag, the existing
environment-based shim path is unchanged.

This implements credential delivery from DN-281; it does not qualify or
authorize a real T3 or Cursor run. The fake-daemon fixtures run without
privileged ownership changes, so they do not exercise a differently owned
file or directory.

## DN-346 — Usage reads validator metrics without aggregation

The Usage route selects a domain by path and a UTC date or the 30-day
total by query parameter. It displays the selected metrics object directly
from the PL-109 endpoint. See the [Usage verification notes](notes/PL-109-ui.md).

## DN-347 — Runner declarations ride the existing queue read

The queue bearer authorizes the project read, not a particular role. A
matching project/role credential is required to record the declaration.
Missing or invalid declarations do not change queue behavior. No new route,
permission, quota, or database field is introduced.

## DN-348 — Runner state is a volatile observation

Keep the latest valid declaration per configured project and role. A poll
is active for twice its effective wait plus five seconds, using monotonic
elapsed time. After that it is stopped; after daemon restart it is unknown
until another valid declaration arrives. This is not process health.

## DN-349 — Verify the Agents runner view against the native daemon

The browser check uses a disposable daemon and its unmodified HTTP
responses, and verifies that the metadata disappears after restart.
See [PL-135](notes/PL-135-runner-metadata.md).

## DN-350 — Domains display catalog counts and use filtered owner reads

The domain and section are URL path parameters. The catalog is authoritative
for overview counts; visible lists cannot reconstruct those counts because
memberships overlap and some records are not visible in lists. Usage totals
come from the existing 30-UTC-day usage response. The domain section never
writes to the daemon or changes filtering on other screens. See the
[Domains verification notes](notes/PL-103-domains-real.md).

## DN-351 — Project list filters use the domain query parameter

Board, Roadmap and project Needs you share `domain` in their URLs and pass
it to the owner API. All domains omits the parameter. The choice follows
links between these views and within Needs you, but does not follow a
project change, Releases, or the all-project inbox.

## DN-352 — Filtered counts come from filtered reads

Board reads each matching page before counting columns; card reveal limits
still apply. Roadmap progress is returned by the API, and Needs you counts
its filtered sections using the existing inbox counting rules. A filtered
inbox never consumes the unfiltered startup response.

## DN-353 — A failed domain read does not broaden the view

Unknown domains and read failures keep the URL selection and surface the
read error. The owner can retry or choose All domains explicitly. Empty
successful responses use the existing empty states. Catalog labels are
rendered as text.

## DN-359 — Publish two optional OpenCode observations on queue polls

Use the PL-135 role-authenticated observation, with no change to queue
results, authorization, quotas or persistence. Only OpenCode declarations
can include `server_state` and `version`. Ignore each invalid field
independently, including duplicate headers.

## DN-360 — Report observed lifecycle, not configured intent

Use the runner's existing lifecycle and the version validated by readiness
or recorded by PL-122 for an identity-confirmed recovery. `up` means a
running server with a current session; `idle` means a running server
without one; `down` means no managed server or a known exit. Missing or
stale observations are unknown, not proof of an exit.

## DN-361 — Keep the OpenCode panel read-only

Render the status as text. Copy the literal `hboard runner run`; do not
assemble or execute a command. Verify rendering against native fixture
responses, separately from the runner lifecycle test with a fake server.
See [PL-93](notes/PL-93-opencode-agents-view.md).

## DN-365 — Keep ACP fixture evidence separate from agent qualification

PL-110 phase 1 demonstrates the stdio exchange and owned-child lifecycle
with a scripted fixture. It does not qualify real MCP, persistence,
authentication, billing or runner integration. Phase 2 needs explicit
owner approval, an owner-provided key and a verified spend cap.

## DN-366 — Start with the narrow ACP v1 stdio client

For PL-45, start with existing dependencies and declare file and terminal
capabilities unsupported. Reassess the SDK if the supported surface grows.
Track permission waits locally and distinguish turn cancellation from
process shutdown. Stop and reap only owned children.

## DN-367 — Qualify ACP agents individually before replacing adapters

Use OpenCode as the first candidate. Keep native adapters and attach
until the required workflows are verified per agent. Registry presence
does not establish billing or feature parity. See [PL-110](notes/PL-110-acp.md).

## DN-368 — Gate interface changes and check error code coverage

Run the UI verification script as part of the gate for changes touching `app/`,
immediately before `b1_readme`. Every stable error code in the Rust sources
must appear in CONFIG_ERRORS.md; the integration test checks this requirement
across crates and reports all missing codes together.

## DN-369 — Accept the OpenCode loopback port reservation race

The OpenCode launch path reserves an ephemeral loopback port, releases it,
and passes it to the server. Another process can take the port in that window
(E-RUN-035). Accepted for now: the failure is reported and nothing is
corrupted. If test fixture diagnostics show this race, revisit the launch
path by letting the server choose and publish its port.

## DN-370 — Reject submissions that cannot be verified without a commit

Validate `commit` in `submit` before applying workflow guards or changing the
step when the workflow would send it to verification. Return `no_commit` and
leave the lease with the submitter so they can retry with the exact commit hash.
Steps that advance directly remain commit-optional. Existing verification
checks and lease expiry behavior stay unchanged.

## DN-371 — claim_next names why its own queue is empty

An empty `claim_next` stays `{ "step_id": null }` and adds `reason`:
`blocked_by:<clause>`, `no_team_match`, `awaiting_human_gate`, or `no_work`.
The clause is the guard name (`spec_rows_approved`, `after_pending`). The
value is computed only from the caller's role, project, and team, and only
from items whose domains that session holds. Another project or domain does
not change the reason. A busy resource is still a tool error.

Two consequences are accepted. First, the cases that returned the tool errors
`unapproved_spec_row` or `after_pending` when nothing else was claimable now
return this success result with `blocked_by:<clause>`; a client that tested
for those errors sees `step_id: null` instead. Second, `no_team_match` tells
the caller that work for its role exists in another team of the same project
and in domains it holds; it reveals nothing about other projects or domains.

## DN-372 — Reject unknown project configuration keys

Unknown keys in role, domain, team, and workflow configuration are errors.
Run `hboard validate` before restarting after an upgrade.

## DN-373 — One CLI error line

`hboard` prints a failed command as `<path>: <CODE>: <message> -> <next>`
on stderr and exits non-zero. `-` is the path when the failure has none.
The message keeps the sentence the command already produced. A listen
address that is already in use is `E-RUN-038` and names that address; the
daemon binds before it creates schedules or starts the sweeper. A filesystem
error is `E-CLI-004` and names the path. Codes live in `docs/CONFIG_ERRORS.md`.
« sous macOS un port réservé dont le connect expire retombe sur l'E-RUN-038 simple ; les tests réels de ce chemin ne tournent que sous Linux »

## DN-374 — Runner stop, diagnostics, and submit permissions

`hboard runner resume` clears the persistent stop marker after the previous
runner has exited. It is idempotent and does not launch a process. `run`
remains the explicit foreground launch command and honors the stop marker,
including when a supervisor attempts to restart the runner.

Both doctor commands return 0 for warnings alone and 2 for failures.
Warnings remain visible in the diagnostic output.

OpenCode allows `hboard_submit` for all roles because the daemon authorizes
submission against the current lease. Generated Codex profiles keep their
static write-grant requirement for exposing `submit`.

## DN-375 — ACP milestone 1 keeps the stdio client narrow

The runner speaks ACP v1 on stdio with the dependencies it already has.
`initialize` sends empty client capabilities, so file and terminal methods
are unsupported. The child environment is cleared and only `PATH` is
passed. `session/new` names `hboard` with arguments `mcp` and an empty
`env` array; the binary name is not rewritten to a host path. DN-381
replaces that empty credential delivery. DN-382 replaces the PATH-only
child environment. A permission
request selects a reject option, or cancels when none is offered. The role
harness is `acp`. The shared `url` field stays required and is not
contacted. DN-379 supersedes the original `daily_tokens` interpretation.

## DN-376 — ACP cancel and doctor are local observations

`session/cancel` and the `max_seconds` deadline end the runner turn with
`E-RUN-144`. Doctor's dry run is `initialize` and `session/new` against
the configured command, then the owned child is reaped. DN-383 adds the
credential-file and allowlist lines. Neither check shows that a model
stopped. Real agents stay out of milestone 1. See
[ACP getting started](ACP_GETTING_STARTED.md).

## DN-377 — Show ACP like the other driven adapters

Runner metadata accepts `acp` and a dotted protocol label `1.0.0` for ACP
v1. The Agents view prints that label and does not invent a server state.
The label is the protocol pin, not an agent build.

## DN-378 — Reject unknown top-level daemon configuration keys

Validation, doctor, and daemon startup share a strict top-level daemon.yaml
schema. A misspelled setting must not silently fall back to a default.
E-CFG-082 names the file and unknown key and lists the accepted names.
This change does not tighten the schemas for nested settings.

## DN-379 — ACP usage is an observed context size

ACP v1 `usage_update.used` is a snapshot, not an increment. Keep the latest
observation for the active session and compare it with `daily_tokens`. This
does not estimate billing or give a spending cap; missing usage cannot
trigger the limit.

## DN-380 — ACP shutdown signals the child process group

The ACP child is started with `process_group(0)`, so its process group id
is its own pid. Stop sends `SIGTERM` to that group, waits briefly, then
sends `SIGKILL` to the same group. The runner signals a group only after
`getpgid` shows that the group id is the child it spawned. This does not
prove a model stopped, and it does not scan the system for other processes.

## DN-381 — ACP MCP credentials stay in a private env file

`session/new` passes `hboard mcp --env-file` with an absolute path. The
runner creates that file mode 0600 in a directory mode 0700 for the
session and deletes it when the child stops. The file holds
`HBOARD_TOKEN`, `HBOARD_URL`, and `HBOARD_PROJECT`. The token is not an
argument, not a child environment variable, and not part of an ACP
message. This follows DN-282 for the shim. It does not open a live MCP
session or qualify a real agent.

## DN-382 — ACP child environment is an explicit role allowlist

`env_clear` still drops the parent environment. The role then copies only
its allowlist. The default is `PATH`, `HOME`, `LANG`, and `TERM`. A
non-empty `env` list on the role replaces that default. There is no
fallback that inherits everything else. `HBOARD_TOKEN` is not a valid
allowlist name.

## DN-383 — ACP doctor observes the scripted credential file and allowlist

Doctor's dry run against the configured command checks protocol version 1,
then the MCP file mode and that a session record contains zero copies of
the credential value, then the names the scripted peer reports. Each line
names `E-RUN-147` or `E-RUN-148` and the runner. A peer that does not
record its environment is a warning, not evidence the allowlist held.
Real agents stay unverified.

## DN-384 — One real ACP agent negotiates, but its MCP list was rejected

OpenCode 2.4.5 speaking ACP accepted protocol version 1, `session/new`
with the `hboard mcp --env-file` entry, and a prompt that ended
`end_turn`. It started the MCP server and then rejected `tools/list`
because `ttlMs` was absent and `cacheScope` was neither `public` nor
`private`. No board session was created and no step was claimed. See
[PL-110 phase 2](notes/PL-110-phase2-real-agent.md).

## DN-385 — A real ACP permission request was rejected

The agent offered `allow_once`, `allow_always`, and `reject_once`. The
client selected `reject`. The turn ended `cancelled`. No allow option
was selected. A second session selected the same option.

## DN-386 — A real ACP usage update is still one context snapshot

Observed `usage_update.used` was 10142 on a tool-search turn and about
4000 on short turns. A later turn reported a smaller `used` than the
turn before it. `daily_tokens` keeps comparing against the latest
snapshot. That number is not a daily sum and not the proxy's request
count. On the tool-search turn the same update's cost amount matched
the proxy counter at that moment. DN-379 stands.

## DN-387 — ACP cancel ended the turn without a long generation to stop

`session/cancel` at `max_seconds` produced `stopReason: cancelled`.
Each of those turns had already settled one small proxy request, and
no later request belonged to that same turn. The runner started a new
turn while the step was still claimable. This does not show that an
in-flight provider generation stops.

## DN-388 — Stopping the real ACP child left its process group empty

After the runner stopped the child it had launched, that process group
had no remaining members. This is one stop of one agent. It does not
prove a model stopped, and it does not search the machine for unrelated
processes.

## DN-389 — `tools/list` is uncached and private

OpenCode 2.4.5 requires `ttlMs` and `cacheScope` on the `tools/list`
result, beside `tools`, not on each tool. `ttlMs` is `0` so the client
does not cache the list: the tools a role may call can change.
`cacheScope` is `private` because the list follows the grants of the
calling role. Each tool entry stays `name`, `description`, and
`inputSchema`. The daemon still authorizes every call.

## DN-390 — The runner does not mint ACP agent tokens

The MCP env file for an ACP session receives the token of the mapped
role, read from the environment variable named by that role's
`agent_token_env`. The operator enrolls that token. The runner does not
create tokens and does not write the queue token into the file, into
`session/new`, or into the child environment. A missing field or an
empty variable refuses the session with `E-RUN-149`, naming the role
and the variable. A malformed name, or the field on an adapter that
does not use it, is the same code at configuration time.

## DN-391 — A real ACP agent joined and claimed with the enrolled token

OpenCode 2.4.5 accepted `tools/list` (12 tools) and called `join`
without a role. The session role was the builder role on the enrolled
token. `claim_next` leased the fixture step. `submit` with an empty
commit returned `no_commit`. The runner queue token was absent from the
journals. See [PL-110 phase 2b](notes/PL-110-phase2b.md).

## DN-392 — Cancel during a stream closed the upstream socket

`session/cancel` sent while a long generation was in flight ended the
turn `cancelled` with no further client chunk and no further forwarded
request. The counting proxy recorded a client disconnect and closed the
upstream connection. That call did not return a measured provider cost.
The counter's unread-cost rule added $0.50 to `cost_usd` only.
`measured_usd` did not include it. This does not show a provider invoice
for generation after the close.

## DN-393 — A missing ACP agent token does not start the process

When `agent_token_env` named an unset variable, the runner printed
`E-RUN-149` with the role and the variable name, journalled
`E-RUN-149`, and did not launch the agent. The counting proxy stayed at
zero requests for that case.

## DN-394 — The ACP doctor ignores SDK variables the macOS Python launcher re-injects

`/usr/bin/python3` is the xcrun launcher. It places `CPATH`, `LIBRARY_PATH`,
`MANPATH`, and `SDKROOT` in the child after the runner has cleared the
environment. The doctor already skipped `LC_CTYPE` and
`__CF_USER_TEXT_ENCODING`. Those four names are platform names as well, so a
parent that exports them does not produce `E-RUN-148`. A name outside that
list still does when the parent exports it and the child reports it.

## DN-395 — Save daemon port changes for an explicit restart

Changing the listener can interrupt active requests and disconnect clients
that still use the old URL. Save the port first and let the local owner
choose when to run `hboard restart`. A paired device can manage the board
from its existing connection. Changing where the service listens requires
the UI file secret from loopback because it affects access for every client.

Change only the `listen` line in `~/.hboard/daemon.yaml` so hand-written comments,
ordering and unrelated configuration survive. Replace the file atomically
so readers see a complete configuration before and after the edit.

The address endpoint stages the audit and replay response in an immediate
SQLite transaction. It checks the original file contents again just before
the rename and syncs the containing directory where supported. It commits
after the rename and restores the original file if the commit fails.

An interruption between rename and commit can leave a saved port ahead of
the audit. On a new request for that saved port, compare it with the most
recent audit entry and record a `local-ui (reconciled)` event if they differ.
The replay response and the audit commit together. Either the interrupted
request key or a fresh key can complete this recovery. If no prior event
exists, record the saved port in both port fields because the previous
value is unknown. This also covers a port set manually. A fresh request
still checks port availability unless the daemon itself holds the listener.

## DN-396 — `related_to` is stored once and read from both sides

`related_to` joins any planning record with any other planning record or
product document. The link is written on the record that creates it. A read
of the other record shows the same link with `direction` `in`. `blocks`
stays derived from `depends_on` and is still not stored. A link to the same
record, a repeated target, or a missing target is refused. There is no cycle
check and no date check for `related_to`.

A reverse write returns `duplicate_link` and keeps the original direction.

## DN-397 — An unsettled `depends_on` keeps a task out of the queue

A task with `depends_on` is not offered by `claim_next` or counted by
`peek_work` until every target is settled. A task is settled when it is
accepted. Every other kind is settled at `approved` or `done`. A missing
target stays unsettled. The empty claim and queue preview name that target
in `next` with `(not found)`. There is
no switch: a record without `depends_on` is unchanged, and the block lifts
on its own when the target becomes settled. A second switch would let two
queues disagree about the same link.

## DN-398 — New records in `links` are created in the parent's transaction

`POST /v1/records` may send `{"type":"depends_on"|"related_to","new":{...}}`
beside links to existing ids. The new rows, their runs, and the parent are
one transaction. They take the parent's domains and the parent's team. A bad
element, a cycle in the resulting `depends_on` graph, more than 10 new rows,
or more than 30 links writes nothing. The response lists the new ids in link
order. Malformed elements report their zero-based index. An idempotency key
replays only the same request. Child keys include the request hash.

## DN-399 — Tags are short labels, indexed like domains

`fields.tags` is a list of strings on every kind. A write trims, lowercases,
drops duplicates, and sorts. Each label is 1 to 32 characters from
`a-z`, `0-9`, `-`, `_`, `/`, and `:`, and a record holds at most 12. The
same key selects product documents. Migration 22 creates `record_tags`.
Migration 23 drops the old triggers and rebuilds the index with the same Rust
normalization used when records are written. One
`tag` parameter filters the board, roadmap, needs-you, the aggregate inbox,
and documents, and combines with `domain` by intersection. An unknown label
is an empty list. A repeated parameter or a comma is `invalid_tag_filter`.
A cursor is valid only with the same filters.

## DN-400 — Role tokens do not write tags

Only the owner may set, change, or remove tags. Role requests carrying tags
are refused with `tags_owner_only` (HTTP 403) when creating records, proposing
documents, submitting evidence, or filing records through a workflow. Approval
of a role-authored product revision copies tags from the previous approved
revision.

## DN-401 — A loopback login session may save the daemon port

`POST /login` with the UI file secret on loopback stores a device token in
the cookie, not the file secret (DN-25). `PATCH /v1/settings/address` used
to accept only the file secret, so the documented Settings path answered
`local_owner_required`.

The daemon marks that device id in memory when the login succeeds. The
address endpoint accepts the file-secret cookie or that marked session,
and only when the peer is loopback and the credential is the `hboard_ui`
cookie. A bearer that is a valid device token or an issued role token
is `local_owner_required` and does not write. The role-token check reads
the agent row by the same SHA-256 the daemon already stores. A bearer
with no agent row and no device row keeps `wrong_credential`.
A paired device, a missing session, and a foreign origin stay refused.
The mark is not written to the device store. It disappears when the process stops, so a
restart requires a new loopback login before the next port save.

## DN-407 — Domain template writes harden only the last path component

A domain activation or removal writes the target by creating a temporary file
in the same directory, syncing it, and renaming it onto the last component.
That component is opened with `O_NOFOLLOW`. A symlink that is already there
is an error.

A parent that is already a symlink is refused. A parent that becomes a
symlink after the check, and a symlink placed on the target between the final
check and the rename, stay known limits for 0.3.0. Those cases are not solved
with `openat`. Rollback does not make a parent swap safe. Inside a project, every path component from the project directory through the
board is checked with `symlink_metadata`, after a relative board path is joined to that project root. A board configured outside the
project is trusted as written up to its deepest existing ancestor: only a
link at the board, or a link below that ancestor, is refused. A swap after
the check is a known limit. A new file is created mode `0666` and the kernel applies umask; a replacement uses `fchmod` to the previous mode before the descriptor is synced. An interruption after
some files are renamed leaves those files; the domains file and the teams file
are written last. There is no on-disk journal. An implicit `default` project with no configured projects reports only the count of open records on a refused removal, not their ids. An explicit project reports at most 20 ids. The open-record read is taken under the board lock after the temporary file is synced and before rename. A commit in that few-millisecond window can still be removed with the domain; that is accepted for a local owner. A SQL prepare failure on the open-record read is an error, except a missing table, which means no records.

The editor lock file `.editor.lock` is removed when the call that created it undoes its edit; ownership comes from an exclusive create of the lock file itself, so a lock file a peer made is never removed, even when this call also created the board directory (that directory then stays if it is not empty), and the lock is
re-checked by inode after `flock`; a failure to open it removes the directories this call made.
A write or removal is refused unless its path is the board plus plain components, so `..` never
reaches outside, and a board spelled through an alias of the project root is walked from the
shallowest spelling of that root, so a link below it is found. A failed directory sync after a
rename restores the previous bytes and mode; a rollback that cannot undo a file says so and
names it. A write that fails before its rename is not rolled back, so a file another process
created meanwhile is left alone. Activation, `hboard validate` and startup choose a project's
board with one function; a project that names `config_dir` is checked at that board only.
Activation checks the board it edits and each configured project's board, never the caller's
unused `.hboard`. With projects configured, `hboard validate` skips the check that refuses a directory standing in
the daemon home, does not probe the caller's `.hboard`, and does not print the no-domain warning
from it; it still reads `~/.hboard/daemon.yaml` and each project's own board. With none configured
it validates the implicit default board in the caller's directory, after that check. A relative
`db_path` is checked on the filesystem only by a command that is about to start a daemon from its
own directory (`up` starting one, `daemon`, `daemon --check`). `validate`, activation, and `up`
attaching to a running daemon check only the shape: the path is not empty, holds no NUL, and does
not end in a separator, `.` or `..`. Whether the file exists, is a regular file, or is writable is
not checked by them. `up` attaching still reads the `.lock` file beside the relative path from its
own directory to display a pid.
`hboard init --port` over an existing daemon.yaml is refused before anything is written.
A relative `db_path` keeps its 0.2.1 meaning: it is opened from the working directory of
whoever opens it. `hboard domain remove` therefore refuses a relative `db_path` and asks for an
absolute one, because it cannot know where the daemon was started.
