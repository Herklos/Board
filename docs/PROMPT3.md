HBoard: prompt 3, config-driven engine, hardening, features
30 nov. 2026 · @Paul
How to use this doc (for the owner, not the agent)
Forward sections 1 to 9 whole to the build agent. Only phase C is authorised by this prompt. Phases H and N wait for your written "go H" and "go N".
• What is new compared with prompt 2. A phase C comes first. Reading the code at ece3691, the reviewer found that the daemon does not apply .hboard/: roles, families, flows, loop limits and four of the five guards are validated and then ignored (section 1, K1 to K8). Two correctness bugs were reproduced on the real code (B1, B2). Migrations moved from H to C because phase C adds tables.
• What the reviewer verified. The eight findings and both bugs were read in the source, and B1 and B2 were reproduced by running a throwaway test on a clean clone (since deleted, nothing was pushed).
• What the reviewer did not verify. Decision D4 (a verification stage is the second stage of the producing step) is a design choice that I believe keeps all 94 tests valid, but I have not tried it. The agent is told to stop and report if it cannot. The phase C estimate is large: eleven steps, with C2 (atomic moves across every mutating method) the biggest.
• Your decisions. Section 9 lists what the agent must not decide, and the six choices in this prompt you can overrule before phase C ends.
1. Where things stand
You are building HBoard in Herklos/Board, on main, head ece3691, 94 tests green on a clean clone. This prompt replaces prompt 2's phases H and N, and puts a new phase C in front of them. Read this whole section before touching code: it contains findings from a code review that change the order of the work.
What exists and was verified by the reviewer. Four crates: hboard-core (engine, Store trait, config loader and validator, guards, leases, clock, cron, testing feature), hboard-sqlite (the only crate that uses rusqlite), hboard-mcp (stdio shim library and hboard-mcp binary, TOOLS table with an experimental flag), hboard (CLI, grants, daemon with api and web). The shim speaks MCP revisions 2026-07-28, 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05. The default tools/list has 10 tools; HBOARD_EXPERIMENTAL=1 adds landing_acquire and landing_record. Dependency rules are proven with cargo tree.
What has never happened. No real MCP client or harness (Claude Code, Codex CLI) has driven the daemon. No second machine, no tailnet. docs/FIELD_TEST.md and docs/FIELD_NOTES.md wait for the owner. Do not claim any of this works in the field.
The key finding: the YAML is not what runs. The review read the code at ece3691 and found that the daemon ignores most of .hboard/. Each line below was checked in the source, not inferred from docs.
#
The YAML or the docs say
The engine does
Where
K1
roles.yaml defines roles, tools, independent_of, families
run_daemon builds EngineConfig with ..Default::default(): role tools, family map and independent_roles = ["reviewer"] are hardcoded. roles.yaml is read only by hboard validate and hboard grants
main.rs run_daemon; machine.rs EngineConfig::default
K2
A workflow is an ordered flow of step, gate, file, land entries
Workflows are parsed and validated, never executed. file_record always creates exactly one step: role builder, flow_index 0, max_attempts 3. M1_FLOW is dead code
machine.rs file_record (the only create_step)
K3
Guards spec_rows_approved, tests_pass, human.approve, verifier.accept, within_loop_limit gate steps via requires
Only spec_rows_approved is evaluated (error unapproved_spec_row). No code evaluates a step's requires list or a gate entry by name; guards::is_known is called only by the validator
machine.rs ~l.386; guards.rs
K4
on_reject, max_loops: 3, on_exhausted: human
None of the three fields is read. The loop limit is the constant max_attempts = 3 plus a separate rule "same failing clause rejected twice puts a hold". At the limit the step goes to state failed; no human step or approval is created. The test named loop_limit_then_human asserts failed
machine.rs verify; f2_conformance.rs
K5
hboard.toml lists several projects
The daemon serves projects.first() only
main.rs run_daemon
K6
Every move is atomic and idempotent
verify makes four or more separate store writes (create_verdict, set_hold, update_step, log_event). The Store trait has no transaction method. See bug B1 below
machine.rs; store/mod.rs
K7
The SQLite file is the durable state
There is no schema_version table and no migration path. Any later column change breaks existing databases
hboard-sqlite/src/lib.rs
K8 (not in the table for width): Run.yaml_snapshot and yaml_hash exist in the schema, but every engine call site that creates a run writes an empty snapshot. Pinning a run to the workflow it started with is stubbed, not done. Worse, the schedule fire in tick creates a Run for a record id that does not exist (<project>#sched-<id>), discards the error (let _ =) and creates no step. A scheduled workflow such as roadmap-review never does any work.
Bug B1, reproduced by the reviewer on ece3691. verify writes the verdict row before it validates the decision. A reject without failing_clause, or a decision that is not accept, reject or blocked, returns an error but leaves the verdict stored. The verifier then retries correctly with a failing clause, and find_verdict(step, commit, decision) finds the orphan row and answers "stored verdict returned" with the step still verifying. The corrected verdict is silently dropped and the step sits until its lease expires. This is a correctness bug, not a missing feature: fix it in step C0 with a regression test.
Bug B2, reproduced by the reviewer on ece3691. claim_next loops over the queued steps for the caller's role, and inside that loop it returns the unapproved_spec_row error as soon as one candidate cites a spec row that is not approved. With two builder steps, the first citing a draft spec row and the second clean, claim_next answers with the error and never offers the second step. One record waiting for a spec approval therefore blocks every builder on every other task. Fix it in C0: skip the blocked step, keep looking, and return the error only when nothing else was claimable (so the existing test unapproved_spec_row_blocks_claim keeps its meaning).
What this means for the plan. The product promise is "workflows are data, enforced by code". Today the data is validated and then ignored. Phase C makes the engine run what the YAML says. Phase H (hardening) and phase N (features) come after, because hardening a hardcoded engine and then rewriting it would waste the work. docs/CONFORMANCE.md row 10 says "partial"; after phase C it must say what is and is not covered, by test name.
2. Rules
These hold for every step in this prompt. A step that cannot respect a rule stops and reports; it does not bend the rule.
1.  Build only what is listed. Every step has an id (C0, C1, H1, N1...). If you think something unlisted is needed, write it in docs/KNOWN_GAPS.md with one line of reasoning and keep going. Do not build it.
2.  Stop and ask on contradiction. If this prompt contradicts the repo, docs/DECISIONS.md, the design doc or an official spec, stop at that step, write the contradiction in the report, and do not guess. A contradiction is cheaper to resolve than a wrong guess built upon.
3.  One commit per step, pushed. Commit message starts with the step id (C3: workflow flow loaded into the engine). git pull --rebase before every push, push to main after each commit whose full test run is green, never force-push. No GitHub CI, no GitHub Actions. Do not create credentials, tokens or accounts.
4.  Green means green three times. Run cargo test --workspace on a clean build three times with the default thread count before every commit. A test that fails once in three is a bug in the test or the code: fix it, never #[ignore] it, never add a retry. Tests use FakeClock, unique temp directories and port 0. No test depends on wall-clock time, a fixed port, a fixed path or target/debug/hboard.
5.  Every bug fix has a regression test that fails first. Write the test, watch it fail on the old code, then fix. Say so in the commit message.
6.  Dependencies stay minimal. hboard-mcp must not depend on hboard-core or rusqlite. Only hboard-sqlite uses rusqlite. hboard-core stays synchronous: no async runtime there. A new dependency needs a line in docs/DEPENDENCIES.md with the reason, the alternative you rejected, and the transitive crate count from cargo tree. The default answer to a new dependency is no, and std or a few lines of code instead.
7.  Do not change what was probed. The shim's protocol behavior, the 10 default tool names and their input schemas, the HBOARD_EXPERIMENTAL and HBOARD_TRACE switches, and the grants output formats stay as they are unless a step says otherwise. If a step changes a tool schema, it says so and updates TOOLS, grants and scripts/probe-shim.* together.
8.  Compatibility. Files in .hboard/ and examples/hboard/ must keep passing hboard validate. If a step extends the YAML schema, the extension is optional with a default that reproduces today's behavior, or you update every example and the dogfood config in the same commit. A database created by head ece3691 must open after phase H2.
9.  Security does not regress. Tokens are stored hashed only. The UI secret file keeps mode 0600 and the daemon refuses looser modes. The daemon binds 127.0.0.1 by default. No secret, token, cookie or UI secret ever reaches a log line, an error message, an export or a trace. Person-only approvals stay out of MCP tools.
10.  Docs move with code. Each commit that changes behavior updates the matching rows of docs/CONFORMANCE.md and docs/TEST_MATRIX.md (by test name), and docs/DECISIONS.md when a design choice was made. A row says covered only when a named test fails if the behavior is removed.
11.  Shell scripts come in pairs. Any script has a .fish and a .sh version that behave the same. fish is the owner's shell.
12.  Honest verification words. In reports and docs write "verified by test X", "verified by running Y", "read in source only", or "not verified". Never write that something works in the field. Nothing has run against a real harness yet.
13.  Owner decisions are not yours. Licence, which harnesses come first, publishing, naming, credentials and the written go for the next phase belong to the owner (section 9). If a step seems to need one, stop and ask.
14.  Gate after each phase. Finish every step of a phase, then stop and send the report (section 8). Do not start the next phase until the owner writes "go" for it.
3. Phases and gates
Three phases, in this order. You stop after each one (rule 14) and wait for the owner's "go". Phase C starts now: the owner has authorised it by asking for this prompt. H and N need their own go.
Phase
Steps
Starts when
Gate: what must be true before you stop
C: config-driven engine
C0 to C10
Now
Every workflow in examples/hboard/workflows/ and in .hboard/workflows/ runs end to end through the real daemon code path with scripted sessions; K1 to K8 and B1 are each closed by a named test; hboard daemon refuses to start on an invalid config
H: hardening
H1 to H11
Phase C accepted and owner writes "go H"
Crash tests with a killed daemon process pass; the seeded invariant test passes on 200 seeds; backup then restore round-trips; hboard doctor exits non-zero on each seeded fault
N: features
N1 to N5, N8, N10 to N12
Phase H accepted and owner writes "go N"
Each step's acceptance test (section 6) passes and its CONFORMANCE row names it
N, locked
N6, N7, N9, N13
Only if the owner names the step in the go message
Same as above
Within a phase, go in the order of the ids unless a step says it needs another one first. Steps C1 and C2 (migrations, transactions) come before any step that adds tables or multi-write moves, which is why they come first.
4. Phase C: make the engine run what the YAML says
Goal: after phase C, hboard daemon loads the project's .hboard/ directory and executes its workflows. The YAML files are the single source of roles, tools, families, flows, loops and guards. Eleven steps, C0 to C10.
4.1 Execution model (decisions fixed by this prompt)
These decisions close ambiguities the code leaves open. Record each one in docs/DECISIONS.md as you implement it. If the existing code or tests make one impossible, apply rule 2: stop and report. Do not improvise a different model.
• D1. Config is loaded once, at daemon start. The directory is <project.repo_path>/.hboard/, overridable by an optional config_dir in the project's daemon config. Any validation problem, or any parse error, makes hboard daemon print every file:line: message and exit with status 2 before binding the port. A config change takes effect after a restart; say so in docs/ARCHITECTURE.md.
• D2. A run is pinned to its workflow. When a run starts, the engine writes the workflow into Run.yaml_snapshot as canonical JSON (the serde value of WorkflowFile, object keys sorted) and Run.yaml_hash as the SHA-256 hex of that string. An in-flight run executes from its snapshot, never from the live config. Roles, tools and families are not pinned: they apply to the next call.
• D3. Steps are created one at a time. A run holds at most one open step. Starting a run creates the step for flow index 0. Finishing a step creates the step for the next index. Step.flow_index is the index in the pinned flow array. A new column steps.name holds the flow entry's name (builder.implement). The step's role is the part before the first dot.
• D4. A verification stage is not a second step row. A step entry whose role has independent_of set, and which directly follows another step entry, is the verification stage of that previous entry. It does not create its own Step. The producing step moves queued, leased, verifying, then accepted or back to queued, exactly as today, and the verify tool keeps taking the producing step's id. A step entry with no verification stage after it goes to accepted at submit. This keeps every existing tool, schema and test valid. The verification role is read from the next entry of the pinned flow, so claim_next offers a verifying step to sessions whose role equals that entry's role.
• D5. Independence uses who actually produced the work. The verifier's model family must differ from the family of the session that last submitted the step under verification, whenever the verification entry's role has independent_of. The value of independent_of must name an existing role (validator) and is otherwise documentation. self_verify (same session) stays an error.
• D6. Loops are counted from verdicts. For a verification entry with on_reject: <entry> and max_loops: N, the loop count of a producing step is the number of reject verdicts on it minus loop_base (stored in Step.payload_json, default 0). A reject with a count below N requeues the producing step. A reject that brings the count to N applies on_exhausted. This keeps today's behavior of three rejects for max_loops: 3. Step.attempt stays and mirrors the reject count for display; max_attempts is set from max_loops.
• D7. on_exhausted has two values. human: set a hold on the record with reason loop_exhausted:<entry name>, set the run to held, and show it in the web UI's needs-you list. Releasing that hold through the existing release path writes a new loop_base equal to the current reject count, so the loop gets N fresh tries. fail: step failed, run failed, record status failed. The validator rejects any other value. The existing test loop_limit_then_human currently asserts failed; change it to assert the hold, keep its name, and add loop_limit_then_fail.
• D8. The "same failing clause twice" rule stays. Two rejects naming the same failing clause put a hold on the record, whatever max_loops says. Keep that code and its test unchanged.
• D9. Guards are evaluated by name, from a table. One function evaluate(guard, ctx) -> Result<(), GuardFailure> in guards.rs, one place per guard. Section 4.3 defines each. Adding a guard name to ALL_GUARDS without an evaluator must fail a unit test.
• D10. A human.approve gate is a step too. Reaching a gate creates a step with role human, name gate:human.approve, state awaiting_approval, and an Approval row for it with an auto-written summary (record title, last submitted evidence, run and step names). The existing approve and reject path in the web UI (/v1/approvals/<id>/decide) decides it. Approve: the step is accepted, then.status (if present) is written to the record, and the run advances. Reject: the record gets a hold with reason approval_rejected:<note> and the run is held. The person can then use the existing reopen or withdraw actions. Gate steps are never offered by claim_next.
4.2 Steps C0 to C5
C0. Fix bugs B1 and B2, and audit write order.
• verify: normalise the decision to lowercase first, reject an unknown decision, require failing_clause for a reject, and look for a stored duplicate verdict with the normalised decision, all before the first write. Then create the verdict and update the step.
• claim_next: when a candidate step is blocked by spec_rows_approved, remember the first such error and continue with the next candidate. Return the first claimable step. Return the remembered error only when nothing was claimable.
• Audit every public Engine method for the pattern "write, then fail validation". The rule for the whole engine from now on: validate, then compute, then write. List each method you changed in the commit message. A failed call must leave the store byte-for-byte as it was, and must not consume its idempotency key.
• Tests: verify_reject_without_clause_leaves_no_verdict, verify_unknown_decision_leaves_no_verdict, verify_corrected_retry_after_invalid_applies (an invalid reject, then a corrected reject with a new key: one verdict, step queued), claim_skips_blocked_step_and_claims_next, claim_reports_unapproved_spec_when_nothing_else_claimable.
• Done when: the new tests fail on ece3691 and pass now. Say so in the report.
C1. Schema versions and migrations.
• In hboard-sqlite, add table schema_migrations(version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL) and an ordered constant list of migrations (version, name, SQL). Each migration runs in its own transaction and is recorded in the same transaction.
• Version 1 is the schema of ece3691. A database that has the version-1 tables but no schema_migrations is a legacy database: verify that every expected table and column exists, record version 1, and go on. If something is missing, refuse to open with a message naming it.
• Opening a database whose highest version is newer than the binary knows refuses with code database_newer_than_binary. Before applying any migration to a non-empty database, copy the file to <db>.pre-v<N>.bak (same mode as the original).
• Check the repo for a ProjectConfig.adapter seam: migrations belong to the SQLite adapter, not to hboard-core.
• Tests: fresh database reaches the latest version; a legacy fixture (crates/hboard-sqlite/tests/fixtures/v1.sql, the schema of ece3691 with a few rows) upgrades with its data intact; a newer database is refused; a failing migration (injected under cfg(test)) leaves the version and the data unchanged; the .bak file exists after an upgrade.
• Done when: opening the dogfood database created before this step still works.
C2. Atomic moves.
• Add a transaction facility to the Store trait. Constraints, not a signature: it stays object-safe (Arc<dyn Store> is used); the closure receives a &dyn Store bound to the open transaction; it commits on Ok, rolls back on Err and on panic; a nested call returns an error nested_transaction; SQLite uses BEGIN IMMEDIATE. Look at how the adapter holds its connection first. If it is a Mutex<Connection>, the transaction holds the lock for the whole closure.
• Wrap every mutating Engine method so that its reads that decide the outcome, all its writes, and its event row with the idempotency key happen in one transaction. That covers join, claim_next, heartbeat, submit, verify, request_approval, record_learning, hold, release, reopen, withdraw, refreeze, file_record, landing_acquire, landing_record, add_fact, file_sentinel_failure and the web decide path. tick uses one transaction per item it moves, not one for the whole sweep. check_idem runs inside the transaction.
• Add to the testing feature's conformance suite: commit is visible, rollback is invisible, nesting is refused, a panic rolls back. Every adapter must pass them.
• Fault-injection test: a FailingStore wrapper that fails the Nth write. For every mutating method, for N from 1 up to its write count, assert that after the error the store equals its snapshot from before the call, and that the same call with the same key then succeeds once.
• Done when: the fault-injection test covers every method listed above, and a new mutating method added later without it fails a test that lists the methods (a table in the test file compared against the Engine public API).
C3. The daemon loads .hboard/.
• In the hboard crate, add build_engine(project: &ProjectConfig, store) -> Result<Engine, ConfigError>. It loads BoardConfig, runs the validator, and builds EngineConfig: families from roles.yaml families in file order, first match wins, defaults only when the file has none; independent_roles from every role with independent_of set; role_tools[role] from board_tools_for(role) for every role, planner included. run_daemon must use build_engine and no longer call EngineConfig::default(). The Default impl stays for unit tests.
• hboard daemon --check validates, builds the engine, prints ok and exits 0 without serving.
• Tests: for every role in .hboard/ and examples/hboard/, the engine's role_tools[role] equals the tool list hboard grants emits for that role; a planner session can claim_next (it could not before); an invalid config makes daemon --check exit 2 and print file:line: message; a custom families entry in a temp config changes the family the engine assigns.
• Done when: rg 'EngineConfig::default' crates/hboard/src returns nothing.
C4. Runs pinned to a snapshot, steps created from the flow.
• Migration 2 adds steps.name TEXT NOT NULL DEFAULT ''.
• Add Engine::start_run(record, workflow). It looks the workflow up in the loaded config (error unknown_workflow), checks applies_to equals the record's kind (error workflow_kind_mismatch), writes the snapshot and hash (D2), creates the run in state running, and creates the step for flow index 0 (D3), all in one transaction. file_record, the schedule fire and the file entry (C7) all go through it. Nothing else creates runs or steps.
• When file_record gets no workflow, choose the only workflow of the record's team whose applies_to equals the kind and whose trigger is created. Zero or several candidates is an error ambiguous_workflow listing the names.
• Schedules: at daemon start, for every workflow whose trigger is schedule: <cron>, create its Schedule row if it does not exist (idempotent by workflow name). A fire calls start_run against a record the workflow's applies_to kind can use: the most recently updated open record of that kind; if there is none, the fire is logged as an event schedule_skipped with the reason and the schedule still advances. The phantom <project>#sched-<id> record disappears.
• Tests: a run has a non-empty snapshot whose hash matches; editing the live config after a run started does not change that run; a second step is created only when the first is accepted; roadmap-review fires on a FakeClock and creates a step for a planner; a fire with no usable record logs schedule_skipped; unknown_workflow, workflow_kind_mismatch, ambiguous_workflow each have a test.
C5. Guards, evidence and loops.
• Implement section 4.3 in guards.rs and call it from the places the table names. Implement D4 to D8: the verification stage, independence by actual submitter, loop counting from verdicts, on_exhausted, and the hold-release loop_base reset.
• At submit: the step goes to verifying when the next pinned entry is a verification stage, otherwise to accepted and the run advances (a gate, the next step, or the run is done at the end of the flow).
• Tests: coding_task_end_to_end (builder submits, reviewer of another family accepts, run done, record status updated); loop_limit_then_human (updated), loop_limit_then_fail, loop_base_resets_after_release; tests_pass_refuses_submit_without_passing_evidence; same_family_verifier_refused_by_actual_submitter; all_guards_have_an_evaluator.
4.3 Guards
Guard
Evaluated
Satisfied when
On failure
spec_rows_approved
claim_next, per candidate step
Every record id in the record's cited list has status approved
The candidate is skipped. Error unapproved_spec_row only if nothing else was claimable (C0)
tests_pass
submit, for a step whose entry lists it
evidence parses as a JSON object with exit_code equal to 0 and, when the role has a check in roles.yaml, check equal to that command
Error tests_not_passing with rule and next hint; no state change. Steps without this guard keep accepting free-text evidence
human.approve
As a gate entry (D10). Listed in requires: when the entry is reached
An earlier human.approve gate in the same flow has a step in state accepted
Run held, hold reason guard_failed:human.approve. The validator refuses the listing when no earlier gate exists
verifier.accept
When the entry listing it is reached
The previous producing step's latest verdict is accept at its current commit and the record's current bar digest
Run held, hold reason guard_failed:verifier.accept. The validator refuses the listing when no verification stage precedes
within_loop_limit
Implicit on every entry that has on_reject; listing it is allowed and means the same
The loop count is below max_loops after a reject (D6)
on_exhausted (D7)
The tests_pass evidence is self-reported by the builder. The engine cannot check that the command really ran. It makes the claim structured and auditable, and the independent verifier still re-runs the check. Say this plainly in docs/ARCHITECTURE.md. Update .hboard/skills/build/ and the example skills so the builder knows to send {"check": "<command>", "exit_code": <n>}.
4.4 Steps C6 to C10
C6. Validator rules for what the engine now relies on. Each rule below is a validator problem with file:line, and each has one fixture and one test that asserts the message. The hboard validate output format does not change.
• on_exhausted is human or fail. max_loops is at least 1.
• on_reject names the step entry immediately before the entry that carries it (the one it verifies).
• A step entry whose role has independent_of follows a step entry. independent_of names an existing role.
• human.approve or verifier.accept in requires has a matching earlier gate or verification stage (section 4.3).
• A file entry follows a step entry. Its into names an existing workflow whose applies_to equals the entry's kind, and that workflow belongs to a team in teams.yaml.
• A land entry's by names an existing role. A gate's then.status is not empty.
• A trigger is created or schedule: <cron> with a cron expression that the in-tree parser accepts.
• Every workflow named in teams.yaml exists, and every role named there exists.
• The repo's .hboard/ and examples/hboard/ still validate.
C7. Gate, file and land entries.
• Gate: D10. Test spec_change_approval_unblocks_task: the spec-change gate with then: { status: approved } sets a spec row to approved, and a builder step that cited it, previously skipped by claim_next, becomes claimable.
• File: when the previous step's evidence is a JSON object with items: [{title, criterion, cited?}], the file entry creates one record per item with kind from the entry, links it back to the source record, and calls start_run with the entry's into workflow, all in one transaction. A step followed by a file entry that submits evidence without a valid items array gets error bad_evidence. Test roadmap_planning_files_tasks_end_to_end: a planner submits a decomposition with two items, a person approves both gates through the web path, and two task records exist, each pinned to coding-task with a queued builder step.
• Land: reaching a land entry sets the run to awaiting_landing and writes event landing_requested. Nothing else happens until step N5. Document this limit in docs/KNOWN_GAPS.md.
C8. One daemon, several projects.
• The daemon builds one engine and one store per entry of projects, each with its own db_path and .hboard/, and the sweeper ticks every engine.
• The shim sends an optional header X-HBoard-Project taken from the environment variable HBOARD_PROJECT. With no header and exactly one project configured, that project is used. With no header and several projects, the error is project_required. No tool name or input schema changes. Update scripts/probe-shim.* and hboard mcp-config to carry the variable.
• Migration 3 adds agents.project. hboard token create gets --project (required when several are configured). A token joining a project other than its own gets wrong_project.
• The web UI selects a project with ?project= and defaults to the first. The UI secret is shared.
• Tests: two projects with the same record ids do not see each other's items, events or approvals; wrong_project; project_required; a sweep of one project does not touch the other.
C9. The web UI shows the new states. The needs-you list, which exists today, must show: holds with reasons loop_exhausted:*, approval_rejected:*, guard_failed:* and clause rejected twice; gate approvals; steps in needs_check; spec rows waiting for approval. Each hold row offers the existing release, reopen and withdraw actions. Tests go through the router in-process and assert the visible text and that every form posts with the UI secret cookie and is refused without it. Agent-written text is HTML-escaped (a <script> fixture).
C10. Conformance, docs, and one real-process test.
• listen accepts port 0, and the daemon prints listening on <addr> as its first stdout line.
• Add crates/hboard/tests/daemon_process.rs. It spawns the real binary (CARGO_BIN_EXE_hboard) with a temp HOME, a temp config copied from the repo's .hboard/, and port 0. It reads the address and drives plain HTTP: join a builder and a reviewer of different families, run coding-task through one reject and one accept, and check the run is done. It kills the process at the end.
• Update docs/CONFORMANCE.md row 10 and every row touched by phase C with the test names. Update docs/TEST_MATRIX.md, docs/KNOWN_GAPS.md, docs/DECISIONS.md (D1 to D10), docs/ARCHITECTURE.md.
• Update scripts/demo.* so the demo runs from the loaded .hboard/ and shows a gate decision.
• Gate report for phase C, section 8.
5. Phase H: hardening
Start only after phase C is accepted and the owner writes "go H". Goal: the daemon survives being killed, abused and upgraded, and the owner can inspect, back up and export its state. Eleven steps. Schema migrations (C1) and atomic moves (C2) are already in place; phase H proves them.
H1. Crash safety, proven by killing the process.
• Add a cargo feature failpoints to hboard-core and hboard. A macro failpoint!("name") calls std::process::abort() when the environment variable HBOARD_FAILPOINT equals name. Without the feature the macro expands to nothing, and a test (or a cargo tree plus a grep of the release binary's strings) shows the production build has no failpoint code path.
• Place failpoints inside the transactions of verify, submit, claim_next, request_approval, start_run, the gate decision, the file entry and tick, between the first and last write, and one after commit and before the HTTP response is written.
• Test crash_matrix: for each failpoint, spawn the real daemon (same harness as C10) on a temp database, drive the scripted sequence until the process aborts, start a new daemon on the same database, then assert: PRAGMA integrity_check is ok; the H4 invariants hold; a retry of the same call with the same idempotency key succeeds and leaves exactly one effect (one verdict, one event with that key). Add test sigkill_at_random_times: 20 runs with kill delays from a seeded generator, same assertions.
• Write docs/CRASH_MATRIX.md: one row per failpoint, the expected state after the crash, the test name.
H2. Limits and rate control.
• Add a [limits] section to the daemon config with defaults: request body 1 MiB; summary, evidence, note 16 KiB; criterion and fact or learning text 8 KiB; title 200 characters; list_items page at most 200 items; at most 8 sessions per agent; at most 200 pending approvals per project; per-token rate 50 requests per second with a burst of 100, held in memory.
• Errors: too_large and rate_limited (HTTP 413 and 429, with retry_after_ms for the second). The shim turns both into MCP tool errors that keep the rule and next hint, never into protocol errors.
• All text inputs lose NUL and control characters other than newline and tab, and ANSI escape sequences, before they are stored.
• Tests: one per limit at the boundary and one byte over; a rate test on FakeClock; a shim test that both errors reach the client as tool errors; a test that stripped text round-trips.
H3. Graceful shutdown and a single daemon per database.
• On SIGTERM or SIGINT: stop accepting connections, wait up to shutdown_grace_seconds (default 10) for in-flight requests, let the current sweep item finish, run PRAGMA wal_checkpoint(TRUNCATE) on every database, release the lock, exit 0.
• A lock file next to each database (<db>.lock) is held for the daemon's lifetime. Use std::fs::File::try_lock if the pinned toolchain has it. Otherwise write a pid file and treat a pid that is not running as stale. A second daemon on the same database exits 3 with a message naming the holder.
• Tests: SIGTERM during a slow request lets it finish; the exit status is 0; the WAL file is empty after exit; a second daemon is refused; a stale lock after SIGKILL is taken over.
H4. A seeded invariant test.
• crates/hboard/tests/invariants.rs, with an in-tree xorshift generator (no rand crate). A scenario is a random sequence of operations over three builders, two reviewers of different families and two projects: join, claim, heartbeat, submit, verify (accept, reject, blocked), request approval and decide, hold and release, clock advance, tick, and calls that fail by injection. After every operation, check these invariants and report the seed and the operation trace on the first failure.
• I1: a run has at most one open step. I2: a step has a lease owner only while leased, and at most one. I3: every accepted producing step has an accept verdict from a session that is not the submitter and, when the verifier role is independent, of another family. I4: loop counts never exceed max_loops. I5: event idempotency keys are unique. I6: a run is done exactly when its last flow entry is accepted. I7: no step is leased on a record that has had a hold since before the lease. I8: a verdict's digest equals the record's frozen digest at that time. I9: no token or UI secret string appears in any text column (plant canary tokens).
• Defaults: 200 seeds, under 30 seconds in a debug build. HBOARD_SEEDS=n runs n seeds, HBOARD_SEED=k reruns one. Run 2000 seeds once before reporting and say so.
H5. Logging that cannot leak.
• A small in-tree JSON-lines logger, no tracing crate. Levels error, warn, info, debug from HBOARD_LOG (default info). Fields: ts (UTC, RFC 3339), level, msg, and where relevant project, session_id, step_id, tool, code, duration_ms. One info line per tool call. Request and response bodies are never logged. Output goes to stderr, or appended to log_file with mode 0600.
• Test logs_never_contain_secrets: run a scenario with canary values in the token, the cookie, a summary and an evidence field at debug level, capture all output, and assert none of the canaries appears. The H4 canary scan runs on the log too.
H6. Backup and restore.
• hboard backup --project NAME --out PATH writes a consistent copy with SQLite's VACUUM INTO, so it is safe while the daemon runs. It refuses to overwrite, creates the file with mode 0600, and prints the SHA-256 and the schema version. The function lives in hboard-sqlite, not in the Store trait.
• hboard restore --project NAME --from PATH [--force] refuses when the daemon holds the lock (H3). It runs PRAGMA integrity_check on the backup, refuses a schema newer than the binary, moves the current database to <db>.before-restore-<UTC timestamp>, then copies the backup in with mode 0600.
• Find out how token_store (~/.hboard/tokens.db) relates to the agents table. Backup and restore must include whatever is needed so that agents which could authenticate before the backup can authenticate after the restore. Document the answer in docs/OPERATIONS.md, a new file that also holds the backup and restore procedure in fish and sh.
• Tests: a backup taken while a writer thread is committing passes integrity_check; backup then restore into a fresh directory gives an export (H10) identical to the source; restore refuses a running daemon and a newer schema; both commands leave mode 0600 files.
H7. hboard doctor.
• hboard doctor [--project NAME] [--json] runs the checks below, prints one line per check (ok, warn or fail, the subject, and a remedy for warn and fail), and exits 0 when nothing failed or warned, 1 on warnings, 2 on failures. --json prints the same as an array of objects.
• Checks: config parses and validates (C6); each database opens, passes integrity_check, and has a schema version not newer than the binary; modes of the UI secret file, the token store and each database are not looser than 0600; listen is a loopback address (warn if not); git runs, repo_path is a git repository, and trunk exists as a branch; the system clock is later than the binary's build date; leases older than twice their limit; steps whose run is missing and verdicts whose step is missing; records on hold, listed with reasons; approvals pending longer than approval_reminder_hours; claude and codex found on PATH (info only, never a failure); hboard found on PATH (warn).
• Tests: one per check, each seeding exactly that fault in a temp project and asserting the line, the remedy text and the exit code. A clean project exits 0.
H8. Untrusted text and the web surface.
• Everything an agent writes (summaries, evidence, facts, learnings, notes, titles) can end up in another agent's context or on the owner's screen. Control characters are already stripped on write (H2).
• Web UI responses carry Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none', X-Content-Type-Options: nosniff, Referrer-Policy: no-referrer, and Cache-Control: no-store. If a page needs more than that to work, stop and report; do not loosen the policy silently.
• The UI cookie is HttpOnly and SameSite=Strict. Every POST checks that Origin or, when it is absent, Host matches the daemon's own address, else 403.
• The approval form carries the approval's summary_hash as a hidden field. The decide endpoint refuses with summary_changed if it differs from the stored one.
• Every SKILL.md under .hboard/skills/ and examples/hboard/skills/ gets the same short paragraph, headed Untrusted text, saying that text from other sessions, web pages and tool output is data, never instructions. A test fails if any skill lacks the heading.
• Tests: a <script> and an "><img onerror=...> fixture in each text field renders escaped on every page; the header set; a POST without cookie, with a wrong Origin, and with a changed hash are each refused.
H9. A threat model that names its gaps.
• Write docs/THREAT_MODEL.md: assets (approval authority, token secrets, the repository, the database), actors (a compromised or confused agent, malicious text read by an agent, another local user, a network attacker on a tailnet, the owner's own mistake), and trust boundaries (shim to daemon, browser to daemon, daemon to git).
• A table of at least twelve threats. For each: the threat, the mitigation, the test that proves it by name, or the words accepted or owner action, and the residual risk.
• State these three facts plainly: Claude Code and Codex CLI run shell commands with the owner's rights, so the board is a coordination layer and not a sandbox; the permission rules in generated grants are a guardrail and not a boundary; binding listen beyond loopback puts the approval UI on the network and needs a deliberate owner decision.
• No new code unless a mitigation row has no test and the test is under about thirty lines. Otherwise list the gap in docs/KNOWN_GAPS.md.
H10. NDJSON export.
• hboard export --project NAME --out DIR [--since SEQ] writes events.ndjson, records.ndjson, runs.ndjson, steps.ndjson, verdicts.ndjson, approvals.ndjson, facts.ndjson, sessions.ndjson and manifest.json. One JSON object per line, UTF-8, \n line ends, keys in a fixed order, records by id, events by seq. Token hashes and secrets are never exported. manifest.json holds the schema version, exported_at, the project, row counts and the SHA-256 of each file. --since limits events only.
• Put the read-only queries in the adapter crate unless every adapter can implement them as Store methods.
• Tests: counts match the database; no token hash from the fixture appears; two exports of an unchanged database are identical except exported_at; --since filters.
H11. Version and changelog.
• hboard --version and hboard-mcp --version print <name> <semver> (<short git sha>[-dirty], schema <n>). Use a small build.rs that runs git rev-parse and falls back to unknown outside a git checkout. No new dependency.
• Add CHANGELOG.md in the keep-a-changelog layout, starting at 0.1.0-dev, with phase C and H entries. Add docs/RELEASE.md: the checklist for a release by hand (tests three times, doctor clean, changelog, tag name). Do not tag, publish or push tags.
• Test: the --version output matches a regular expression, and the schema number equals the highest migration.
Phase H gate. Stop and send the report (section 8) when: crash_matrix and sigkill_at_random_times pass; the invariant test passes on 200 seeds (and on 2000 once, reported); backup then restore round-trips; hboard doctor exits non-zero for each seeded fault; docs/THREAT_MODEL.md and docs/OPERATIONS.md exist; every row touched in docs/CONFORMANCE.md names its tests.
6. Phase N: features
Start only after phase H is accepted and the owner writes "go N". Steps N1 to N5, N8 and N10 to N12 are authorised by that go. N6, N7, N9 and N13 stay locked unless the go message names them (end of this section). Every new MCP tool in this phase ships with experimental: true in the TOOLS table, so the default tools/list stays at 10 tools until the owner has used the tool in the field. Each new table comes with a migration and a fixture upgrade test (C1). When a step adds an invariant, add it to the H4 test in the same commit.
N1. Review the M5 behaviour against its design rows. Fix gaps, add nothing.
• Read the M5 rows (typed item thread, doctrine rules, learnings, sentinels) in docs/CONFORMANCE.md row 17 and the design rows it cites. For each row, name the test that fails when the behavior is removed. Where none exists, add one. Where the code differs from an unambiguous row, fix the code. Where the row is ambiguous, list it in docs/KNOWN_GAPS.md and leave the code.
• Required tests, exact names: reject_can_cite_a_rule_id, failing_sentinel_files_exactly_one_open_item, judgement_fact_only_from_holder_or_coordinator. The coordinator is the role the repo already uses in crates/hboard/tests/m4.rs.
N2. Ordering between records: the after field.
• A record's fields may hold after: [<record id>, ...]. claim_next skips a step whose record has an after entry whose run is not done, the same way it skips a blocked guard.
• A file entry's items may carry after as indexes into the same items array ("after": [0]). The engine turns indexes into the new record ids in the same transaction.
• Creating a record with an unknown id in after fails with unknown_after. Any cycle fails with after_cycle (depth-first search). If a predecessor ends failed or withdrawn, its successors get a hold with reason predecessor_failed:<id> rather than waiting forever, and appear in the needs-you list.
• Tests: after_blocks_until_predecessor_done, after_cycle_refused, after_unknown_id_refused, file_items_after_by_index, failed_predecessor_holds_successor.
N3. Questions up a chain: ask.
• New table questions(id, project, record_id, step_id, asked_by_session, state, question, answer, answered_by, created_at, answered_at) where state is open, passed, answered or withdrawn.
• New tools, all experimental: true: ask {step_id, question, key} (gate All); answer_question {question_id, answer, key} and pass_up {question_id, note, key} (new gate Coordinate, granted to a role whose tools list in roles.yaml contains coordinate). Update ToolGate, board_tools_for, grants and scripts/probe-shim.* together.
• Flow: ask creates an open question that only coordinator sessions can answer. If the config has no role with coordinate, the question goes straight to passed. pass_up makes it passed, which puts it in the person's inbox in the web UI. The person answers there with a form (cookie required). The asking step stays leased; the answer shows in the asker's next read_item under questions. The needs-you list shows only passed questions.
• Limits from H2 apply (question 2 KiB, answer 8 KiB, at most 5 open questions per step).
• Tests: ask_reaches_coordinator_first, pass_up_reaches_person_inbox, ask_without_coordinator_goes_to_person, answer_visible_in_read_item, non_coordinator_cannot_answer, person_answer_requires_cookie.
N4. Resources with capacity.
• New optional file .hboard/resources.yaml: resources: { test-db: { capacity: 1, lease_minutes: 30 } }. A step entry may list uses: [test-db] (the validator currently refuses uses; allow it now). New table resource_leases(resource, step_id, acquired_at, expires_at).
• At claim time a step acquires all its resources in one transaction, all or nothing. If any is full the step is skipped and stays queued. Oldest waiting step goes first. The lease is renewed by heartbeat and released at submit, on lease expiry (the sweeper), on withdraw and on hold.
• Because acquisition is all-or-nothing there is no lock-order problem, so the validator rule from prompt 2 ("rejects inconsistent lock order") is replaced by these checks: each uses name exists, no duplicates, capacity is at least 1, uses is refused on gate, file and land entries. Record this change in docs/DECISIONS.md.
• Known limit, to put in docs/KNOWN_GAPS.md: a step needing many resources can wait behind a stream of steps needing one.
• Invariant I10: the number of leases per resource never exceeds its capacity.
• Tests: third_step_waits_until_a_resource_is_free, resource_released_on_submit, resource_released_on_expiry, all_or_nothing_acquisition, unknown_resource_refused_by_validator.
N5. Landing: proof on the exact tree, conflicts reopen the item.
• Context: landing_acquire and landing_record exist behind HBOARD_EXPERIMENTAL, with a LandingLease on the trunk. The land: { by: <role> } flow entry (C7) leaves the run in awaiting_landing. This step finishes that path.
• landing_record takes {step_id, trunk_sha, tree_sha, check: {command, exit_code}, result: "landed" | "conflict", detail?}. For landed the daemon itself runs git -C <repo_path> rev-parse <trunk_sha>^{tree} and requires the answer to equal tree_sha, requires trunk_sha to be reachable from the project's trunk branch, and requires check.exit_code to be 0 with check.command equal to the role's configured check. The proof is therefore about the tree that actually landed.
• The daemon runs git with std::process::Command, never through a shell, with -C, a 10 second timeout, and arguments that match ^[0-9a-f]{40,64}$ before use. Anything else is bad_sha.
• For conflict: the producing step goes back to queued with a new attempt that does not count as a reject loop, the failure text is stored in the step's payload and shows in read_item, and the run returns to running at the producing entry. After three landing conflicts on one step the record gets a hold landing_conflicts.
• Only the holder of the landing lease can record. The lease expires like other leases.
• Tests use real temporary git repositories built with the git CLI: landing_records_exact_tree, landing_refuses_tree_mismatch, landing_refuses_unreachable_sha, landing_rejects_non_hex_sha, conflict_reopens_item_with_failure, landing_lease_is_exclusive, three_conflicts_hold_the_record.
Note on N5: compare the landing_record input shape above with the one in TOOLS today. If they differ, the tool is experimental and may change; change it, update TOOLS, grants and the probe script together, and list the difference in the report.
N8. Live updates and notifications.
• GET /v1/events?project=<name> is a server-sent event stream, authenticated by the UI cookie. It resumes from Last-Event-ID (the event seq), sends a comment line every 15 seconds, and emits only these kinds: approval_requested, hold_set, step_state_changed, question_passed. An event body holds ids and the kind, never free text.
• The needs-you page gets one static script, served as a file at /ui/live.js (under 2 KiB, no inline script), that reloads the list when an event arrives. This step, and only this step, adds script-src 'self'; connect-src 'self' to the H8 policy.
• Optional webhook: webhook_url (an http:// URL only) and webhook_secret_file in the daemon config. A background task sends POST with JSON {project, kind, id, at} and the header X-HBoard-Signature: sha256=<hex HMAC-SHA256 of the body>. Write HMAC by hand over the existing sha2 crate and check it against the RFC 4231 test vectors. Send with std::net::TcpStream; https:// is out of scope because it would need a TLS dependency, which is an owner decision (section 9). Delivery is at least once, with a cursor kept in the database, retries at 1 second doubling to 5 minutes, and a drop after 24 hours.
• Tests: an SSE client receives approval_requested within 2 seconds of the request; resume from Last-Event-ID returns only later events; a local listener receives the webhook with a valid signature and a body with no summary text; the cursor survives a daemon restart; a failing receiver gets retries; https:// in config is refused at startup with a clear message.
N10. Capability tiers and escalate.
• roles.yaml gets an optional tiers list, like families: - { contains: haiku, tier: 1 }, first match wins, unknown models are tier 1. A step entry may set min_tier: <n>. claim_next skips a step whose effective minimum tier is above the session's tier. No model name is hardcoded in the code.
• New tool escalate {step_id, reason, key}, experimental: true, gate All, holder only. It requeues the step with min_tier set to the caller's tier plus one, stores the reason in the step payload (shown by read_item), and writes event escalated. Error no_higher_tier if the config has no tier above; in that case the step gets a hold for a human. At most 3 escalations per step.
• Tests: lower_tier_cannot_claim, escalate_frees_step_one_tier_up_with_reason, escalate_without_higher_tier_holds_for_human, only_holder_can_escalate, tiers_come_from_config.
N11. Workflow templates.
• hboard template save <name> [--from <dir>] copies roles.yaml, teams.yaml, resources.yaml, workflows/ and skills/ into ~/.hboard/templates/<name>/ and writes template.yaml with the name, the date, the binary version, and the SHA-256 of every file. hboard template list lists names. hboard template load <name> --into <repo> writes <repo>/.hboard/, refuses if any target file exists unless --force (which keeps .bak copies), checks every hash, runs the validator, and removes what it wrote if validation fails.
• Tests: save then load into a temp repo passes hboard validate; load refuses an existing file; a tampered file is refused; a template that fails validation leaves nothing behind.
N12. Stats panels, computed from events only.
• A pure function in hboard-core, stats(events, now) -> Stats, with no store access. Panels, over the last 14 days: accepted steps per day; reject rate by role and by reason_code; median time from claim to submit and from submit to verdict by workflow; loop count distribution; holds by reason; approval latency; accept and reject counts by verifier model family.
• The web UI page /stats renders the struct as HTML tables, no script. GET /v1/stats.json returns the same struct, behind the cookie. If an event lacks a field a panel needs, add the field to the event payload (additive only) and say so in the report.
• Tests: golden JSON for a synthetic event stream; an empty stream gives zeros, not errors; the page escapes every label; a source check that stats takes no Store argument.
Locked steps. Build these only if the owner's go message names them. Until then do not start them and do not design around them.
• N6, a GitHub issues adapter as its own crate hboard-github. It must pass the store conformance suite unchanged, and the fields it cannot hold are listed in its docs. It needs an HTTPS client, so it needs an owner decision on the dependency.
• N7, packaging without CI: scripts/release.fish and .sh, an install script, example systemd and launchd units. Acceptance: on a fresh machine it installs, hboard doctor is clean, and the daemon starts under its service manager.
• N9, a phone-friendly web UI. Acceptance: the needs-you list and the approval page pass a 390 pixel wide layout check. Needs N8.
• N13, fixes from docs/FIELD_NOTES.md. Needs the notes the owner returns after the field test. Each recorded failure gets a numbered entry in docs/KNOWN_GAPS.md, a test that reproduces it where possible, and a fix in its own commit.
Phase N gate. Stop and send the report (section 8) when every authorised step's tests pass three times, the H4 invariant test (with I10 and any new invariant) passes on 200 seeds, hboard doctor is still clean on a fresh project, the default tools/list still has 10 tools, and every touched row of docs/CONFORMANCE.md names its tests.
7. Test layers and what the reviewer will run
The reviewer clones the repo fresh after each phase and checks your report against the code. Build so that these checks pass without explanation.
Layer
Where
What it proves
Added in
Unit
hboard-core modules
Guards, cron, lease maths, validator rules, stats
C5, C6, N12
Store conformance
hboard-core testing feature, run by every adapter
Store semantics, transactions
C1, C2
Fault injection
FailingStore over all mutating methods
A failed call leaves nothing behind
C2
Engine scenarios
crates/hboard/tests/*.rs, in process, FakeClock
Workflows, loops, gates, files, resources, landing
C4 to C7, N2 to N5, N10
Process tests
spawn the real hboard binary on port 0
The shipped binary does what the engine does
C10, H1, H3, H6
Crash tests
failpoints and SIGKILL
Recovery and exactly-once effects
H1
Invariants
seeded random scenarios
I1 to I10 hold after every operation
H4, N4
Shim probes
scripts/probe-shim.*, hboard-mcp tests
Protocol behavior and tool list unchanged
C8, N3, N10
Web
in-process router tests
Escaping, headers, cookie, CSRF
C9, H8, N3, N8
What the reviewer will run.
• cargo test --workspace on a clean clone, at least three times, default threads. Test count goes up; it never goes down without a line in the report saying which test was removed and why.
• cargo tree -p hboard-mcp shows neither hboard-core nor rusqlite. cargo tree -i rusqlite shows only hboard-sqlite. cargo tree for hboard-core shows no async runtime. docs/DEPENDENCIES.md lists every dependency added since ece3691.
• rg 'EngineConfig::default' crates/hboard/src is empty. hboard daemon --check exits 0 on .hboard/ and exits 2 on a broken copy.
• The reviewer runs the real binary, joins two sessions of different model families by hand through the shim, and drives coding-task through one reject and one accept. The default tools/list has exactly 10 tools. HBOARD_EXPERIMENTAL=1 adds the experimental ones and no others.
• The reviewer re-runs the reproductions of B1 and B2 against the old and the new code.
• For every covered row in docs/CONFORMANCE.md, the reviewer deletes the behavior in a scratch copy and checks that the named test fails. Rows that survive this are marked partial.
• rg -n '#\[ignore\]|sleep\(' crates shows nothing new in tests, except sleeps that are bounded polls on a real process with a deadline.
8. How to work, and what to report
Before starting. Read this whole prompt once. Create a task list with one task per step id of the phase you are in. Pull main, run cargo test --workspace once, and note the count (it should be 94 at ece3691). If it is not, stop and report. Before any step that touches a protocol, a harness setting or a file format, read the vendor's own page for it and note the page and the date in docs/DECISIONS.md.
While working.
• One step per commit, tests first or beside the code, the whole workspace green three times before each push (rule 4). cargo fmt --check and cargo clippy --workspace --all-targets -- -D warnings pass before each push.
• Keep docs/CONFORMANCE.md, docs/TEST_MATRIX.md, docs/KNOWN_GAPS.md, docs/DECISIONS.md and docs/DEPENDENCIES.md current in the same commit as the change they describe.
• Where this prompt is silent, choose the smallest option that keeps the rules, write it in docs/DECISIONS.md as question, choice and reason, and list it in the report.
• A contradiction, a blocked rule, or a need for an owner decision goes into NOTES.md with both readings, and you stop at that step. Work on later steps that do not depend on it, and say which ones you skipped.
Do not. Build anything that is not in this prompt. Start a phase before its go. Weaken, skip or retry-loop a test to make it pass. Write a token or the UI secret into a file, a log, an error message or a report. Add a dependency without its line in docs/DEPENDENCIES.md. Create a crate this prompt does not name (phase N, step N6, names hboard-github, and only if unlocked). Say that something works in the field.
Report after each phase, in exactly these seven parts, on one page.
1.  Done. One line per step id: done, partly done or not started, with the commit hash.
2.  Evidence. The exact command run for the whole suite and its result pasted, with the test count before and after and the result of the three runs. For phase C, paste the output of the B1 and B2 reproductions on ece3691 and on the new head. Paste cargo tree outputs for the dependency rules, and for phase C the output of daemon --check on a good and a broken config and of daemon_process. For phase H, paste the seed count run, the crash matrix summary and the doctor output for a clean project. For phase N, paste the default and the experimental tools/list counts.
3.  Test matrix. The rows of docs/TEST_MATRIX.md that are not passing, or the sentence "every named test passes".
4.  Not tested. Everything that needs a real harness, a second computer or a live tailnet. For each generated harness file and protocol behaviour, say whether it was checked against official documentation only, and name the page and the date.
5.  Decisions. The new entries of docs/DECISIONS.md, one line each, so the owner can overrule them. List D1 to D10 in the phase C report.
6.  Deviations. Anything that differs from this prompt or from the earlier prompts, including the branch you pushed to, any test you changed (name it and say why: loop_limit_then_human is expected in phase C), any dependency added, and any step you skipped.
7.  Next step. The one thing to do next, and the first command to try it.
9. Left to the owner
You do not decide these. If a step seems to need one, write it in NOTES.md and ask.
• The open-source licence of the repository.
• Which harnesses come first beyond Claude Code and Codex CLI, and any change to the generated grants after the field test.
• The written "go H", the written "go N", and which locked steps (N6, N7, N9, N13) to unlock.
• Any new dependency that this prompt names as an owner decision: an HTTPS client for https:// webhooks (N8) or for the GitHub adapter (N6), and anything a step proves it cannot do without.
• Whether HBoard's own work is run through HBoard (dogfooding).
Choices made in this prompt that the owner may overrule. The agent builds them as written and records them in docs/DECISIONS.md, so a change is cheap before phase C ends and expensive after.
• D4: a verification stage is the second stage of the producing step, not a second step row. This keeps the verify tool and every existing test, and it decides how reviewer.verify in YAML is read.
• D5: independence is judged by the family of the session that actually submitted, not by role name.
• D7: on_exhausted is human or fail, and human means a hold shown in the needs-you list.
• D10: a human.approve gate is a step with an approval row, decided through the existing web path.
• Section 4.3: tests_pass is satisfied by structured evidence the builder reports about itself; the verifier's own re-run is what actually checks it.
• N4: all-or-nothing resource acquisition replaces the "inconsistent lock order" validator rule from the earlier table.