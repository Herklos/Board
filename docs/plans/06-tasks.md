PL-133 adds an OpenCode turn deadline and optional per-role UTC token budget.
The runner defers exhausted roles and aborts active turns at the observed
limit; neither guard changes board lease ownership. Reported cost is logged
only. In the [PL-94b live trial](../notes/PL-94b-opencode-real.md), passing
local evidence advanced the builder step to review. Both guards fired,
the token counter blocked admission after restart, and a killed
OpenCode child was relaunched without transferring the active lease
(DN-331–333, DN-342).

PL-112 phases B and C: one T3 restart with no active thread kept threads, settings and sessions (the application's own session was replaced) and cost about nine seconds; a leased fixture became `needs_check` on daemon restart; the duration limit hit live (`E-RUN-137`, host `interrupted`) on paid turn five of six, with the third client reused and no fourth. See [the run report](notes/PL-112-t3-run.md#phases-b-and-c--restart-and-duration-limit-2026-12-06), DN-313 and DN-314. Restart with an active thread, model-side stop and unattended cost guards remain open.

PL-113 publishes the [T3 owner getting-started guide](../T3_GETTING_STARTED.md)
following live qualification with known limits (DN-340).

PL-112 phases B and C: one T3 restart with no active thread kept threads, settings and sessions (the application's own session was replaced) and cost about nine seconds; a leased fixture became `needs_check` on daemon restart; the duration limit hit live (`E-RUN-137`, host `interrupted`) on paid turn five of six, with the third client reused and no fourth. See [the run report](../notes/PL-112-t3-run.md#phases-b-and-c--restart-and-duration-limit-2026-12-06), DN-313 and DN-314. Restart with an active thread, model-side stop and unattended cost guards remain open.

PL-112 phase A rerun 8 established that the previous writer client fails
runner reuse cleanly with `E-RUN-138`, while one client registered with
the runner callback can serve both roles (DN-311). It verified re-offer
on a new supervised Cursor thread. Both turns completed naturally;
remote interruption remains unverified (DN-312). See the
[live run report](../notes/PL-112-t3-run.md). PL-113 remains open.

PL-112 rerun 6 stopped before staging because a separate runner OAuth
client would exceed the approved residual-client budget (DN-288).
PL-132 adds `oauth_client_id_env` so rerun 7 can use one registered
client for the writes and the runner (DN-289). Live qualification
and PL-113 remain open.

PL-112 rerun 7 continuation verified project-scoped Cursor MCP delivery,
join/claim/submit, and credential cleanup in one supervised turn
(DN-296). Re-offer and independent T3 state readback remain open.

PL-112 rerun 7 lifted the client-budget blocker but stopped before disposable
project creation under the no-ambient-rights rule (DN-295). No live tasks ran.

PL-112 rerun 6 stopped before staging: the runner registers a separate
OAuth client, exceeding the approved residual-client budget (DN-288).
Live qualification and PL-113 remain open.

# 06. Tasks

Status: planned. Task ids here are `PL-nn` so they never collide with work-order numbers (WO), UI orders, N items or DN entries. Whoever lands one takes the next free WO or UI order number and writes it next to the id.

Agent column: **R** is a Rust agent (`crates/`), **U** is the UI agent (`app/`). The UI agent never edits `crates/`; a daemon change it needs goes into `app/docs/UI_API_REQUESTS.md` first.

Size is S (under a day), M (one to three days), L (more than three days) of agent work. Every task also lands its rows in `docs/CONFORMANCE.md` and `docs/TEST_MATRIX.md`, passes `bash scripts/verify.sh`, and is not done on the agent's word alone: a different agent or the owner reruns the acceptance.

## Wave A: navigation, settings, agents (no storage change)

| Id | Agent | Size | Depends on | What | Acceptance (testable) |
| --- | --- | --- | --- | --- | --- |
| PL-01 | R | S | none | `title` and `description` (at most 400 characters) in `.hboard/roles.yaml`, validated, with an error code | Longer description refused; roles without them still load; fixture in `examples/` updated |
| PL-02 | R | M | PL-01 | `GET /v1/agents`: one row per identity with its projects and roles, live sessions per project and in total, enrolled machines, health flags; project filter; no secret in any response | Contract test; a grep test proves no token or hash in the body; flags for stale session and unused role |
| PL-03 | R | S | none | `GET /v1/settings` (read-only: listen, public URL, paths, adapters, versions) and `GET /v1/about` | Secrets redacted by a test that sets a fake token and looks for it in the body |
| PL-04 | U | M | PL-03 | Settings screen with sections; Devices moves to `/settings/devices`, old `/devices` redirects; New item becomes a button on the Board, `/new` kept; navigation per plan 01 | Browser checks at phone and desktop widths; no route removed; the redirect works; the lifecycle script passes |
| PL-05 | U | M | PL-02 | Agents view: identities with projects and roles, descriptions, sessions, machines, flags, project filter, read only | Browser check with a fixture world; no token visible in the DOM |
| PL-06 | R | M | PL-03 | Phase 2 of settings: an allow-list of settings the owner may change from the app, each change an event, restart-required ones say so | Changing a non-listed key is refused; the change appears in the event log |

## Wave B: storage foundation

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-10 | R | L | none | `ContentStore` trait, capabilities, revision model, digest, content conformance suite in `hboard-core` (`testing` feature) | Suite compiles with no adapter; core still has no tokio, axum, reqwest or rusqlite |
| PL-11 | R | L | PL-10 | SQLite content store, migration with fixture upgrade test, publish outbox, content mirror of approved revisions | Existing tests unchanged; suite passes on SQLite; schema bump has the pre-upgrade copy |
| PL-12 | R | M | PL-11 | Routing config, validation codes in `docs/CONFIG_ERRORS.md`, doctor output of capabilities | Each invalid routing case has a code and a test; no `content:` section behaves as today |
| PL-13 | R | M | PL-11 | Drift detection and the Needs-you item (adopt or overwrite) | Fake adapter edited outside: document becomes `drifted`, canon excludes it |
| PL-14 | R | L | PL-11 | Backup mirror: snapshot, NDJSON tail, manifest, retention, `dir` and `command` targets, `hboard mirror status/run/verify`, `hboard restore --from-mirror` | A set restores to a clean directory and doctor is clean; a flipped byte is refused; restore refuses a live database |
| PL-15 | R | S | PL-14 | Doctor warning when the newest set is older than twice the schedule; Settings shows mirror status | Time-injected test, no sleep |
| PL-16 | R | L | PL-10 (HTTP client allowed if needed) | Anytype adapter behind an experimental flag, types and properties created if missing, recorded-server tests | Passes the content suite against a recorded or fake server; no test needs a running Anytype; open points of plan 03 verified and written in the adapter's doc |
| PL-17 | R | L | PL-10 (N6 re-scope agreed) | GitHub content adapter (files with front matter; releases and milestones mapping) | Passes the content suite; token only from the environment |

## Wave C: project management

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-20 | R | M | PL-11 | Kinds `epic`, `release`, `milestone` (and `risk`, `idea` if room), `phase` extends `roadmap_phase`; typed link vocabulary and validation | Unknown link type refused; existing `roadmap_phase` records still load |
| PL-21 | R | M | PL-20 | Guards `links_resolve`, `no_dependency_cycle`, `dates_ordered`, `epic_has_acceptance`, `release_content_done` | One test per guard, each refusing and accepting |
| PL-22 | R | M | PL-20, PL-21 | Workflows `roadmap-change`, `release-prepare`, `release-run`, shipped as examples, and the PM role trio in `hboard init` | Role independence enforced as for dev; a reviewer of the drafter's family is refused |
| PL-23 | R | M | PL-22 | Owner-authored proposals enter after `draft`; restore of a previous revision is a proposal | Approved revision unchanged while pending |
| PL-24 | R | M | PL-22 | Epic decomposition brief feeds the planner; no task before an approved epic; epic done by guard | End-to-end test with the fake agents |
| PL-25 | R | S | PL-20 | `GET /v1/roadmap`, `GET /v1/releases`, `GET /v1/releases/:id` | Contract tests |
| PL-26 | U | L | PL-25 | Roadmap view, Releases list and page, milestones and dependencies list, proposal forms, PM diffs in Needs you | Browser checks; a proposal appears in Needs you with its diff |

## Wave D: product documents

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-30 | R | M | PL-11 | Kinds `vision`, `persona`, `design`, `experience`; `decision` gains `supersedes` and the accepted/superseded states | Superseded decision is readable and excluded from canon |
| PL-31 | R | M | PL-30 | Workflow `product-change`, product trio in `hboard init`, token schema and the deterministic checks (parse, contrast, orphan tokens) | Failing contrast pair refused before review |
| PL-32 | R | L | PL-30 | Canon: deterministic selection, budget, recorded with the frozen bar, `GET /v1/canon/preview`, read-only for builders | Reproducibility property test; truncation recorded; builder write refused on route and on MCP |
| PL-33 | R | S | PL-30 | Document read API and revisions with diffs | Contract tests |
| PL-34 | R | S | PL-31 | Token export (HBoard JSON; DTCG JSON and CSS variables after the format is verified against the current specification) | Export is deterministic and byte-stable |
| PL-35 | U | L | PL-33 | Product area: lists, document page, history and diffs, propose a change | Browser checks; drifted and pending states visible |
| PL-36 | U | M | PL-33, PL-34 | Theme page with preview and current-versus-proposed diff, client side only | Visual check on light and dark; no network call for the preview |

## Wave F: several projects and the organization level (plan 08)

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-50 | R | M | none | One token for several projects with a role per project: create, show, revoke; same hash in each project database; rollback on partial failure; doctor consistency check | Joins in each listed project, `wrong_project` in another; revoke refuses it everywhere on the next call; failure in the second project leaves nothing valid in the first |
| PL-51 | R | S | PL-50 | `hboard enroll` with several `--project` flags writes one MCP entry per project with one token variable | Generated claude-code and codex files are golden-tested; the token itself is never written |
| PL-52 | R | M | none | Roles library in `daemon.yaml`, `use:` in `roles.yaml`, narrow-only validation with codes | Widening refused with its code; no library behaves as today; descriptions inherited |
| PL-53 | R | L | PL-32, PL-52 | `inherits` config with cycle and kind validation, read-only cross-project lookup, canon from inherited documents, canon snapshots at claim, `overrides` link, impact list for the shared project's approvals | Every acceptance line of plan 08 section 3; no write path from a consuming project |
| PL-54 | R | S | PL-53 | Doctor: unresolved inherited source, token present in only some listed projects, snapshot store size | One test per warning |
| PL-55 | U | M | PL-02, PL-53 | Project-aware Settings and Agents (inheritance, library, one row per identity); inheriting projects shown on a shared document | Browser checks with a two-project fixture world |
| PL-56 | R, U | M | PL-50 | Needs you across projects: read-only aggregate, each item opens in its own project | Aggregate equals the union of the per-project lists; acting on an item uses its project |

## Wave G: start harnesses from the CLI (plan 09), ON HOLD

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-60 | R | M | WO 13 landed | `hboard run <role>`: resolve project and role, identity, per-role config with absolute paths, worktree, minimal environment, `exec` of the unmodified harness with an initial prompt (Unix); Claude Code and Codex built in | Works from any directory; no token in files, arguments, logs or process list; no `hboard` wrapper left on Unix |
| PL-61 | R | S | PL-60 | Doctor checks for harness binaries, versions and the flags used, read from the installed binary's help; never opens credential files | Fixture binaries that lack a flag are reported; a grep test finds no credential path in the sources |
| PL-62 | R | S | PL-60 | `hboard run --all` with tmux, or printed commands without it; no key sending | Pane per role in a test using a fake multiplexer binary |
| PL-63 | R | M | PL-60 | Generic harness entry in configuration (binary, argument template, environment) | A fake harness started through it receives the expected arguments and environment |
| PL-64 | U | S | PL-02 | Agents view shows the exact command to start a role, copy only | Browser check; nothing in the app starts a process |
| PL-65 | R | M | PL-60 | Optional headless runner with the API-key guard for Claude and an explicit choice for Codex | Refusal without a key with explanation; one bounded task then exit |

## Wave H: the autonomous work loop (plan 10)

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-70 | R | M | none | Tool `peek_work` sharing the eligibility code of `claim_next`; per-session loop counters on the daemon; loop settings in `roles.yaml` with validation codes | Property test: `claimable > 0` exactly when `claim_next` would return a step; settings out of range refused |
| PL-71 | R | M | PL-70 | `hboard hook stop` and `hboard hook session-start`: stdin JSON in, decision out, short timeout, fail open, no secret in output | The decision table of plan 10, with a fake harness; canary test; daemon down allows the stop |
| PL-72 | R | S | PL-71, WO 13 landed | `hboard enroll` writes the hook configuration for claude-code and codex and prints the one start line; Codex trust step explained | Golden files for both harnesses; existing output otherwise unchanged; verified against the installed binaries |
| PL-73 | R | M | PL-70 | Tool `wait_for_work`, bounded long-poll; reviewers (roles with `independent_of`) default to 30 minutes of idle waiting, other roles to 0 | Returns early on new work, never exceeds its maximum, time injected; the defaults per role kind are tested |
| PL-74 | R | S | PL-70 | `queue` and `next` fields in `submit` and `verify` results | Present when work remains; absent keys do not break existing tests |
| PL-75 | R | S | PL-71 | Update the shipped skills (build, verify, plan) with the loop and idle rules and one shared standing text used by the session-start hook | Skill text and hook text come from one source (test) |
| PL-76 | U | S | PL-02, PL-70 | Agents view shows loop state and reason for stopping; Needs you shows a stuck session | Browser check with a fixture world |
| PL-77 | R | S | PL-75 | Recipes for keeping roles alive without a person (plan 11): `claude --bg`, a Desktop scheduled task, `/loop`, `/goal`, in the shipped skills and the field-test checklist, from the same single source as the standing text of PL-75; plus a field-test script that answers the "not verified" list of plan 11 | Skill text carries each recipe with its limits; the single-source test still passes; the checklist has one line per unverified question with its observed answer once run |

## Wave I: session adapters and the runner (plan 11)

APPROVED on 2026-12-05: the owner decided to build three driving adapters beside `attach`. Build order: (1) the shared runner (PL-82, PL-83, PL-85, PL-86); (2) `t3` first, because T3 Code is already installed and signed in on the owner's Mac mini (PL-80, PL-84, PL-111 to PL-113); (3) `opencode` to completion (PL-88 to PL-95), where PL-89 and PL-94 wait for an API key and a spend cap from the owner; (4) `acp` later (PL-110 then PL-45), deprioritised. Earlier notes: the official features listed in plan 11 are still tried first for the Claude-only case (PL-77); PL-82 adds a read-only token kind and the owner's go for it is recorded here as given by this decision on 2026-12-05.

| Id | Agent | Size | Depends on | What | Acceptance |
| --- | --- | --- | --- | --- | --- |
| PL-80 | R | S | none | Done (2026-12-05): T3 Code spike on the Mac mini, no product changes. Host CLI read and launch verified without T3 OAuth; Cursor loaded project MCP, but HBoard rejected the join token. | [Spike findings](../notes/PL-80-t3-code.md): evidence, untested cases, and adapter recommendation. |
| PL-116 | R | S | PL-80 | Done. Part 2 of the T3 Code spike (2026-12-06), no product code. Confirmed the loopback MCP OAuth challenge and rejection of host session bearers; authenticated thread tests remain blocked on an isolated provider login. | `docs/notes/PL-116-t3-code-2.md` records all eight outcomes and the remaining PL-84 prerequisites. |
| PL-110 | R | S | none | LATER (deprioritised on 2026-12-05, start after the `t3` and `opencode` adapters work). Study, no merge to the product code: the Agent Client Protocol as a driving route. Read the spec and the registry, then drive one real ACP agent over stdio from a minimal client with the real `hboard mcp`: MCP entry passed at session start, permission requests answered with a deny, cancel, resume, what the client must implement (file and terminal requests), a Rust client crate or a hand-written one, billing mode per agent | A notes file `docs/notes/PL-110-acp.md` with each question answered yes, no or untested, with the command that shows it, and a recommendation on whether one `acp` adapter could replace per-agent adapters |
| PL-111 | R | S | PL-84, PL-85 | Partial: `hboard doctor` checks the configured T3 build pin, pairing environment and local config. Server version, protocol, authenticated reachability and OAuth scopes remain unverified pending a read-only contract (DN-267). | One test per warning and per refusal; observed build mismatch refused with its code |
| PL-112 | R | M | PL-84, PL-111 | Done with documented limits ([run report](../notes/PL-112-t3-run.md), 2026-12-06): live pairing, per-project MCP delivery of HBoard tools to a supervised Cursor thread, join, claim_next and submit accepted, one-client reuse (DN-311), re-offer on a new thread (DN-312), host restart with no active thread (DN-313), the runner duration limit against the host's `interrupted` state (DN-314), runner revocation with the same-bearer `401`. Not verified: that the model stops acting after an interrupt, host restart during an active turn, T3-side supervised approval, deletion of OAuth clients (3 inert clients remain). 5 of 6 paid Cursor turns used. | A written run report with exact versions, counts and prompt count; demonstrate runner-side limits without treating interrupt acknowledgement as stop; the canary token absent from every output |
| PL-113 | R | S | PL-112 | Owner documentation complete: [setup, first driven thread and cleanup](../T3_GETTING_STARTED.md). [PL-112](../notes/PL-112-t3-run.md) supplies the live evidence; no new live run for PL-113. | Paths, examples and diagnostics checked against the repository; live limitations carried forward |
| PL-128 | R | S | DN-275 | [Static MCP delivery spike](../notes/PL-128-t3-cursor-mcp-delivery.md) complete at the T3 pin. DN-280 recommends scoped inline delivery with runner enforcement unchanged; the pinned launch input has not been shown to expose it. | Evidence for source gating and MCP approval, ranked reversible options, and a separate live tool/credential qualification before PL-113 |
| PL-129 | R | S | PL-128 | [Static registration follow-up](../notes/PL-129-t3-mcp-registration.md) complete. DN-281 identifies a disposable T3 project override feeding Cursor inline MCP; no launch parameter or Cursor configuration change required. | Owner-authorized project staging, private credential delivery, and separate PL-112 verification of tool use and cleanup under unchanged enforcement before PL-113 |
| PL-130 | R | S | PL-129 | Done: private MCP shim credentials via `hboard mcp --env-file`, DN-282. | File mode exercised against a fake daemon only; real project registration and qualification remain in PL-112. |
| PL-131 | R | S | PL-129, PL-130 | Static inspection complete: [full-access consent and owner-local staging](../notes/PL-131-t3-fullaccess-scope.md), DN-285–DN-286. | Owner decision and live verification remain in PL-112; no writer grant or project change was made. |
| PL-81 | R | S | none | Name the current behaviour `attach`: a `SessionAdapter` enum with one variant, an additive `session_adapter: "attach"` on each session of `GET /v1/agents`, docs wording. No trait, no migration, no config key until a second adapter exists | No behaviour change: existing tests and golden files pass unchanged except the one added key; the key is `session_adapter`, never `adapter` (storage already uses it); docs name the default |
| PL-82 | R | S | PL-70 | Done. `runner` token kind and a read-only long-poll queue endpoint (counts per project, role, team), sharing the eligibility code of `claim_next` and `peek_work`. Needs the owner's go (new auth surface) | Property test: the count is above zero exactly when `claim_next` would return a step; a runner token cannot join, claim, read content or write; revoke works at once |
| PL-83 | R | M | PL-81 | Done. `hboard runner` skeleton: owner config, kill switch, UTC daily and per-role caps, cooldown, failure breaker, fake adapter and fake queue. The real queue client is PL-114. | Shared-lock gate passed, including injected-clock tests and a daemon binary symbol check. Packaging and the port-7878 probe were not run. |
| PL-114 | R | S | PL-82, PL-83 | Done. HTTP client for the runner's read-only `QueueSource`; `hboard runner` validates queue access and prints counts. | Shared-lock gate passed. Real daemon tests cover wakeup, revocation, domain refusal, restart and the GET-only route boundary. Packaging and the port-7878 probe were not run. |
| PL-115 | R | S | PL-83 | Done. Release, install, update, uninstall and rebuild handle `hboard` and `hboard-runner` together. The runner is not a service. See DN-225 through DN-229. | Shared-lock gate passed, including failpoints, port-free packaging tests and the README checks. `n7_packaging` compiled but was not run; `scripts/verify.sh` was not run because it probes port 7878. |
| PL-84 | R | M | PL-80, PL-116, PL-119, PL-83 | PRIORITY 1. Runner wiring, loopback OAuth and supervised lifecycle implemented against a fake T3 server. Stop is unsupported; live qualification (PL-112) and doctor (PL-111) remain open. | A fake T3 server in tests; version mismatch refused with its code; a canary token never appears in any output |
| PL-85 | R | S | PL-83 | Done. Each adapter instance declares `api_key`, `subscription` or `local`. Unattended Claude on a subscription and unverified adapters require their respective per-role opt-ins. Sibling runner doctor reports declarations, reachability, version pins and limits. | Shared-lock gate passed, including refusal and warning tests and the daemon symbol boundary. Packaging and the port-7878 probe were not run. |
| PL-86 | U | S | PL-02, PL-83, PL-135 | Done: native per-role runner metadata renders in the read-only Agents view. See [PL-86 notes](../notes/PL-86-agents-view.md). | Chrome check on a fixture daemon with no response interception; copy does not start a process |
| PL-135 | R | S | PL-82, PL-83 | Done: [volatile runner declarations from authenticated queue polls](../notes/PL-135-runner-metadata.md), DN-347–DN-349. | Targeted HTTP tests and native Chrome check confirm scope, liveness, unchanged queue behavior, and reset on daemon restart |
| PL-87 | R | S | PL-82 | Spike, no merge to the product code: drive a real `opencode serve` 1.19.x (a real provider key) with the real `hboard mcp` and a fixed initial text; answer the "Not tried" list in plan 11, write the findings with exact versions | A notes file with each question answered yes, no or untested with the command that shows it; a recommendation between the classic and `/api/...` surfaces |
| PL-88 | R | M | PL-83, PL-87 | Done: runner-only `opencode` adapter with classic HTTP, exact pin, minimal writer for rendered rules, fixed prompt and redacted lifecycle. | Green local gate with fake-server lifecycle, authentication, reconnect, recovery, permission denial and canary tests. Real-key runs and doctor are separate tasks. |
| PL-117 | R | M | PL-83, PL-88 | Done. The runner persists start intents and role quotas, verifies OpenCode process identity, and adopts listed sessions without replay. It reconciles adapter state; the queue credential cannot read daemon leases. | The shared-lock gate passed, including SIGKILL before launch and during a session, PID mismatch, UTC quotas and corruption, runtime permissions and credential redaction, and doctor migration. DN-250 through DN-256. |
| PL-118 | R | S | PL-114 | Done. A role can receive an unchanged, nonempty offer after its own session ends or its start fails, subject to cooldown, daily caps and the failure breaker (DN-212). | Shared-lock gate passed. Real-daemon coverage checks retry after a failed start, the cap, and unchanged snapshots across daemon restart. |
| PL-119 | R | S | PL-116 | Partially verified (2026-12-06): headless OAuth pairing, scope enforcement, thread readback after restart and bearer revocation on disposable T3. Cursor enabled in disposable settings; three threads failed at SDK authentication despite the real HOME. | [Evidence and remaining acceptance gates](../notes/PL-119-t3-code-3.md). PL-84 still requires an authorized SDK login to qualify live control and token delivery; PL-112 remains the end-to-end gate for PL-113. |
| PL-120 | R | M | PL-114, PL-85, PL-88, PL-118 | Done. `hboard runner run` drives one loop per role with a private queue cursor, a `fake` or `opencode` adapter, the stop marker, and the existing role limits. Restart reconciliation stays in PL-117. | Shared-lock gate passed with real-daemon fake and OpenCode fixture tests for caps, revocation, human wait, clean stop and credential redaction. Packaging and the port-7878 probe were not run. |
| PL-121 | R | S | PL-90, PL-120 | Done. The runner reloads the working directory's role declaration before each OpenCode launch, using the same `board_tools_for` and permission renderer as generated grants and OpenCode configuration, respectively (DN-230, DN-231). | Real-daemon tests cover exact rules for builder, reviewer, coordinator, and observer, grant removal between sessions, and credential canaries. |
| PL-122 | R | M | PL-91, PL-92, PL-105, PL-121 | Done. Forward instance domains, share the pure configuration renderer with doctor, and publish credential-free, owner-only server state (DN-245 through DN-249). | Shared-lock gate passed. Real-daemon and Python fake-server tests cover scope, pure renders, state lifecycle, unauthenticated health and credential redaction. Packaging and the port-7878 probe were not run. |
| PL-123 | R | S | PL-117 | Done. The runner stops a confirmed OpenCode survivor with obsolete credentials or a unique survivor behind an unpublished launch fence. It checks the executable, start time, socket ownership and unauthenticated loopback health before signalling; ambiguous roles stay deferred (DN-258 through DN-262). | Shared-lock gate passed. Real-daemon and Python fake-server tests cover obsolete credentials, unpublished state, foreign identity, ambiguity, and independent process and socket checks. The packaging service test and port-7878 probe were not run. |
| PL-89 | R | S | PL-87 | Real-key run of the PL-87 questions left untested (denied-call reason, pending ask and reject, idle re-prompt token cost, abort timing and lease state, the session's provider field). Needs a key and the owner's go for paid calls | `docs/notes/PL-87-opencode-serve.md` answers every question yes or no with output and names the provider field |
| PL-90 | R | S | PL-88, PL-98 | Done: ordered OpenCode rules from the daemon's role tool listing, with exact grant-free reads and environment-only HBoard MCP references. Domain-effective data is not exposed (DN-222, DN-223). | Green local gate; exact config goldens, grant monotonicity, deterministic order and token canary. |
| PL-91 | R | M | PL-88 | Done. Start OpenCode on queue work, warm without a model call, stop after 60 idle seconds by default, share a two-server default cap, and log per-server RSS. | Shared-lock gate passed. Injected-time tests cover admission, warmup, idle stop, unchanged offers, human wait, and credential redaction. Packaging and the port-7878 probe were not run. |
| PL-92 | R | S | PL-88, PL-85 | Done. OpenCode doctor checks the binary, version pin, billing, rendered configuration and unauthenticated loopback health. | Valid and invalid renders; protected, absent, stale and unauthenticated servers. |
| PL-93 | U | S | PL-86, PL-88, PL-122, PL-135 | Done: [read-only OpenCode state, version and literal start command](../notes/PL-93-opencode-agents-view.md), DN-359–DN-361. | Targeted HTTP tests, fake OpenCode server and native Chrome fixture; no real OpenCode server |
| PL-94 | R | M | PL-89, PL-91 | Done with documented limits ([PL-94](../notes/PL-94-opencode-real.md), [PL-94b](../notes/PL-94b-opencode-real.md), 2026-12-06, xAI `grok-4.3`, OpenCode 1.19.6, 0.114 USD of the 50 USD cap): join, claim, accepted submit, idle re-prompt, marker stop, per-turn deadline (E-RUN-139), daily token guard (E-RUN-140), server relaunch with an active lease (DN-341). Not verified: provider-side stop after an abort, automatic resumption of work after reattach. Real key and proxy files deleted. | A written run report with exact versions, counts and costs; every limit shown to stop the run |

PL-94 (DN-330) is partial: the [paid runner report](../notes/PL-94-opencode-real.md)
verifies join, claim, idle re-prompt and stop, but accepted submission,
active-turn duration, and recovery of a leased step are still open.
PL-133 is a prerequisite for unattended paid OpenCode use.

PL-89 (DN-310): the real-key probe verified permission denial and
rejection, idle re-prompt usage, and `model.providerID` through an
off-repository counting proxy. Abort and lease state remain open.
See [the probe findings](../notes/PL-87-opencode-serve.md#pl-89-real-key-results-through-a-counting-proxy).
PL-94 was not started.
| PL-95 | R | S | PL-94 | Owner documentation complete: [pinned setup, spend controls and first driven session](../OPENCODE_GETTING_STARTED.md), linked from the README (DN-358). Manual `attach` described; queue-aware `session.idle` plugin non vérifié. | Links, configuration and diagnostics checked against the repository; live evidence from PL-94 and PL-94b, no new live run |
| PL-96 | R | M | none | Done. Plan 13: optional `domains.yaml`, validation and a domain membership table with legacy backfill | Validator, daemon restart, single-statement page and mirror restore tests |
| PL-97 | R | M | PL-96 | Done. Optional manager, executor and validator classifications for skill selection, metrics and display; existing role identities and permissions stay unchanged. Authority consolidation is deferred to PL-97b and requires per-skill caps. | Both shipped configurations classify every role and preserve the permission baseline. Class validation, doctor warnings and owner serialization are covered by tests. |
| PL-98 | R | M | PL-96 | Done. Plan 13: effective permission (role cap, union of the item's domains), strict multi-domain claims, and inherited workflow filing | Exhaustive permissions, explicit refusals, workflow and product regressions, and [real-daemon and gate evidence](../OVERNIGHT_REPORT_45.md) |
| PL-99 | R | S | PL-96 | Done. Plan 13: token allowed domains (`hboard enroll --domain`) and narrowing at join (`HBOARD_DOMAINS`) | Tests for refusal, narrowing and one-time assignment of legacy tokens to the configured default |
| PL-100 | R | M | PL-96 | Done. Plan 13: `GET /v1/domains` and a `domain` filter on the list endpoints | Contract doc and tests; old clients unaffected |
| PL-101 | R | S | PL-99 | Done. Plan 13: 30 UTC days of usage by domain through the read-only API and CLI | Per-domain counters match fixture sessions and items before and after a real-daemon restart |
| PL-102 | R | M | PL-96 | Done. Plan 13: kinds `goal` and `memory` with the approval flow and deterministic extracts | A memory note is not served before approval |
| PL-102b | R | M | PL-102 | Done. Inventory of memory read paths, owner-only pending approval preview, and redaction of draft fingerprints | [HTTP, MCP and CLI inventory](../DOMAINS_API_CONTRACT.md#où-une-note-memory-peut-apparaître); registration and real-daemon regression tests |
| PL-103 | U | M | PL-100 | Done. Plan 13: Domains screens on read-only daemon data, replacing the sample data | [Two-domain browser check](../notes/PL-103-domains-real.md) compares counters and checks hostile text and 320/768/1280 px layouts |
| PL-104 | U | S | PL-100 | Done. Plan 13: domain filter on the board, roadmap and project Needs you | URL-scoped GETs; [browser and API comparisons](../notes/PL-104-domain-filter.md) |
| PL-105 | R | S | PL-99, PL-88 | Done. Validate per-instance domains against the agent token, then forward `HBOARD_DOMAINS` to OpenCode and reference it in the local MCP entry (DN-232 through DN-234, DN-245). | Excess scope is refused, an approved narrowing reaches the child, and an undeclared scope is not inherited. |
| PL-106 | R | M | PL-96 | Done. Plan 13: kind `papercut` and the MCP tool `report_papercut`, with caps, a daily cap per session, a refusal code for secret-looking text, domains from the item or the session, and the existing approval flow | Tool and flow tests; oversize and secret-pattern refusals; text shown as text; old clients unaffected |
| PL-107 | R | S | PL-96 | Done. Plan 13: `hboard export evals --domain` as JSON lines of rejected items with their reasons, optional papercuts | Golden-file test; no token or secret in the output; empty domain gives an empty file and a clear message |
| PL-108 | R | S | PL-101 | Done. Plan 13: optional `skill` name and digest at join, stored per session, usage by skill in the agents API | Old sessions without it unchanged; two digests of one skill are told apart in a real-daemon test |
| PL-109 | R | M | PL-100, PL-101 | Done. Plan 13: read-only validator metrics per domain and period (verdicts, accepted-then-owner-rejected, and D9 reversals) in the API and CLI | Counts match a fixture history; the definition is written down in the contract doc |
| PL-109-UI | R | M | PL-109 | Implemented; operator gate pending. Usage displays validator metrics from the read-only API by domain and UTC period. See [verification notes](../notes/PL-109-ui.md). | Browser values match API and CLI in two populated domains; browser observes GET only |

## Wave E: later

| Id | Agent | Size | What |
| --- | --- | --- | --- |
| PL-40 | R | M | Notifications for approvals and mirror failures (timing decided with the owner) |
| PL-41 | R, U | L | Portfolio view across projects |
| PL-42 | R | M | Native S3-compatible mirror target, after the shared HTTP client decision |
| PL-43 | R | M | Built-in encryption for mirror sets |
| PL-44 | R | M | Superseded: the `opencode` adapter is built as PL-88 to PL-95 (decided 2026-12-05) |
| PL-45 | R | M | `acp` adapter over stdio, one adapter for every ACP agent. Approved for later on 2026-12-05; starts after the study PL-110 and after the `t3` and `opencode` adapters work. Depends on PL-83, PL-110 |

## Suggested order and parallelism

- Wave A can start now and runs in parallel with the first half of wave B. PL-04 and PL-05 wait for their APIs; they can start from fixtures.
- Wave B is the critical path. Nothing in C or D can start before PL-11.
- C and D are independent of each other after PL-11 and can run with two Rust agents and the UI agent.
- Wave F: PL-50, PL-51 and PL-52 are independent of storage and can start with wave A. PL-53 waits for canon (PL-32). PL-56 is the most useful early item for daily use once there are several projects.
- Anytype (PL-16) and GitHub (PL-17) do not block C and D: the SQLite content store is the default.
- Wave I (decided 2026-12-05): PL-82, PL-83, PL-85 first; PL-80 can start now. Then `t3` (PL-84, PL-111, PL-112, PL-113), which needs no key. `opencode` (PL-88 to PL-93) can be built in parallel by a second Rust agent against a fake server; PL-89 and PL-94 wait for the owner's key and spend cap. `acp` (PL-110, PL-45) comes last. PL-86 shows any adapter's name, so it serves all three.
