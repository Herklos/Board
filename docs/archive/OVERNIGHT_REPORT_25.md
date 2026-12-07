# WO-25 — Enroll hooks and the stuck-session inbox

PL-72 now writes lifecycle hooks for Claude Code and Codex. The owner inbox appends
`stuck_sessions` after `questions`. The UI contract is in `docs/LOOP_UI_CONTRACT.md`.
DN-98 and DN-99 record the implementation choices. Schema version remains 12.

## Enrollment and API bytes

- Claude Code role settings add a `hooks` key. The MCP JSON and `hboard grants`
  goldens retain their prior bytes.
- Codex adds or merges `$CODEX_HOME/hooks.json`. Enroll reports its path as
  written or kept in human and JSON enrollment output and prints one `/hooks` review reminder to stderr. Codex
  role TOML and profile bytes retain their prior shape.
- Both human launch lines source the private role environment and end in
  `go`. The Claude Code line includes `--mcp-config` and uses `--` to
  terminate its variadic option. Existing credential delivery uses the
  original human export block, JSON output, or mode-600 environment file.
  The generated harness files and the launch line carry no credential.
- Only the new `stuck_sessions` member is appended to the inbox writer.
  Existing inbox fields keep their byte order. The empty inbox path skips event queries entirely, including the fixture
  with 3,000 unrelated events. No existing golden file needed editing. The three new harness goldens are
  `enroll-single.settings.json`, `enroll-multi.settings.json`, and
  `enroll-codex.hooks.json`.
- Commands resolve `hboard` on PATH, as the MCP shim does. Both use a
  ten-second handler timeout. SessionStart matches startup, resume, and
  compact.

## Acceptance evidence

- `enroll_writes_golden_project_configs_and_one_credential_per_harness`
  compares single and two-project output for both harnesses, checks the
  credential canary, and reenrolls Codex after a user command is added.
- The enrollment flow tests in `w13_first_run.rs` check both printed
  launch commands. `b1_readme` checks the documented CLI surface.
- `hand_written_inbox_matches_serde` covers the additive inbox bytes.
  `hook_decision_table_against_a_real_daemon` exercises the populated
  item, release and inactivity, bounded evidence with a hostile record
  title, other daemon-side stop reasons, owner access, and role-token
  denial. `two_sessions_on_one_token_stay_separate_and_fail_open` covers
  daemon unavailability.

## Installed harness checks (2026-12-03)

Checked the [Claude Code Hooks reference](https://code.claude.com/docs/en/hooks)
and [Codex Hooks reference](https://developers.openai.com/codex/hooks).
Installed versions were Claude Code 2.1.335 and Codex CLI 0.173.0. Their
CLI help showed an interactive positional prompt.

Claude Code ran in print mode with the enrolled role settings and MCP
file, a fresh fixture project and daemon, and the sole prompt `go`.
The fixture supplied the project instructions and a passing Rust test.
The daemon observed three claims and three submissions, followed by
Stop snapshot and commit requests. The stored loop state was
`stopped/queue_empty`. In a separate active invocation, sending SIGINT
ended the process with exit 0. The daemon saw the MCP policy lookup and
no claim, submit, or Stop snapshot or commit after the interrupt.
This tested terminal SIGINT on a one-shot invocation.

The installed Codex app server discovered both commands in the generated
JSON. `hooks/list` reported a ten-second timeout, no warnings or errors,
and `untrusted` for both. The guarded SessionStart command returned the
expected context under Bash and Fish with a fixture environment, and did
nothing without it. The installed CLI loaded the profile and listed
the `hboard` MCP server as enabled. The host account was signed in. The disposable
Codex home was signed out, and newly generated commands require the
person's `/hooks` review. The live Codex three-item run and interrupt
remain pending that review. The generated Codex files and fake-harness
daemon path are covered by the Rust tests.

## For UI-12 / paste into app/docs/UI_API_REQUESTS.md

Read `docs/LOOP_UI_CONTRACT.md` for the owner-only `GET /v1/needs-you`
`stuck_sessions` items and the existing per-session `loop` fields
under `GET /v1/agents`.

## Rust gate

Verified on the fast-forward to `d601ce9`. The gate used an ignored
prebuilt UI bundle whose source and Exact pin matched this checkout, so
the embedded app passed the existing N7 launchd check.

```text
cargo fmt --all -- --check: exit 0
== build + cargo test --workspace
   tests: 519 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 451 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 970 tests (default 519 + failpoint 451)
```
