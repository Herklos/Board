HBoard: overnight work order, C12 to N and backlog
30 nov. 2026 · @Paul
This order lets the build agent work unattended for about ten hours from its own start time and leave main green, tagged and documented, so the owner can review the night in thirty minutes. It replaces the "stopped, waiting for go" gates for the items listed in section 1, and for nothing else.
The agent needs two documents: this order and prompt 3 ("config-driven engine, hardening, features"). Prompt 3 says what each step must do and its acceptance tests. This order says in which sequence to work, what is authorised, how to behave when nobody is watching, and when to stop. If they conflict, prompt 3 wins on what a step does, this order wins on sequence, authorisation and operating rules.
Ten hours is a target, not a promise: the session can end earlier. Every rule below exists so that any stop, at any minute, leaves a green main and a progress file that says exactly where things stand.
Before the owner sleeps
• Forward this order and prompt 3 together, in one message, to the build agent.
• Check that origin/main is at 6e96355 or later and that the build machine has at least 10 GB free (df -h .) and will not sleep.
• Strike through any line in section 1 that you do not want; a struck line is treated as locked.
Morning check (fish)
git pull --ff-only
git log --oneline checkpoint/start..HEAD | wc -l
bash scripts/verify.sh
cat docs/OVERNIGHT_REPORT.md
ls docs/BLOCKED_*.md
1 Authorisation and scope
The owner gives, in writing and by forwarding this document, a go for every row marked "go" below. Nothing else is authorised. Decisions D1 to D10 of prompt 3 stand and are not reopened tonight.
Item
Status
Note
C12 browser forms
go
first real work item
H1 to H11
go
this is the written "go H"
N1, N2, N3, N4, N5, N8, N10, N11, N12
go
this is the written "go N", for these steps only
N6, N7, N9, N13
locked
stay locked; do not start, do not design
B1 to B10 (section 5)
go
extra work defined in this document
R1 to R4 (section 5)
go
audits, run last or when the queue runs dry
Licence, releases, publishing crates, GitHub settings or CI
not authorised
owner decisions
New dependencies of any kind
not authorised
see section 8
Two standing rules from prompt 3 apply to every new feature tonight. A new MCP tool ships with experimental: true, and the default tool set stays at 10. A new HTTP route that is not an MCP tool (status, export, doctor) is fine, but it is owner-only: UI cookie or the local CLI, never a role token.
The exact content and acceptance tests of every H and N step are in prompt 3; this order never redefines them, it only sequences them.
2 First fifteen minutes
Before any feature work, set up the safety net. If any of these steps fails and cannot be fixed in 30 minutes, apply stop condition S1 in section 7.
1.  git pull --ff-only. Confirm that HEAD is 6e96355 or a descendant and that the working tree is clean. Record git rev-parse HEAD.
2.  Save this order as docs/WORK_ORDER.md and prompt 3 as docs/PROMPT3.md, verbatim. If prompt 3 did not arrive with this order, say so in the progress file and use the copy already in the repository if there is one; never invent step content. Commit as docs: store work order and prompt 3.
3.  Create docs/OVERNIGHT_PROGRESS.md with the start time (date -u +%FT%TZ), the target end time (start plus 10 hours) and the baseline numbers below. This file is the memory of the night: reread it after every item.
4.  Baseline, recorded once and never edited afterwards: cargo test --workspace total (expected 151), compiler warning count, and whether cargo fmt --check and cargo clippy --workspace are clean. A tool that is clean at baseline becomes part of the gate. A tool that is not clean is reported but never made a gate tonight, and the existing warnings are not fixed in passing.
5.  Tag checkpoint/start and push the tag.
6.  Write the gate as a pair, scripts/verify.fish and scripts/verify.sh, doing the same thing. It stops at the first failure and ends with one line, VERIFY OK <n> tests, only when everything passed:

    ◦ build and cargo test --workspace, under timeout 900;
    ◦ cargo fmt --check and clippy if clean at baseline;
    ◦ the dependency rules: cargo tree must show rusqlite only under hboard-sqlite, and no storage crate under hboard-core;
    ◦ daemon --check on the shipped example configuration;
    ◦ scripts/probe-shim.sh against a throwaway daemon with a temporary HOME and port 0;
    ◦ no leftover hboard process started by the run.
7.  Prove the gate once: on a throwaway branch break one test on purpose, confirm that verify fails with a non-zero exit and no VERIFY OK line, then delete the branch. Commit the scripts as Q0: verify gate, push, tag checkpoint/gate-ready.

From here on, "verify" means bash scripts/verify.sh, and no commit reaches origin/main without a VERIFY OK line on that exact tree.
3 The queue, in dependency order
Work top to bottom. Timeboxes are ceilings in minutes (S 30, M 60, L 90 unless stated), not targets. At the ceilings the queue adds up to about 30 hours, on purpose: the queue must never run dry before hour 10, and a typical item takes a third of its ceiling. Stop at the 10 hour mark wherever you are (section 7).
#
Item
What
Needs
Box
1
Q0
verify gate, section 2
none
30
2
C12
browser forms work: shared JSON and urlencoded extractor, 303 redirects, six named tests
Q0
60
3
B1
README truth test; remove the known-bug block
C12
20
4
H2
limits
C12
60
5
H5
JSON-lines logging, no secrets
H2
60
6
H3
graceful shutdown and lock file
H5
90
7
B7
concurrency stress
H2, H3
45
8
H1
crash matrix with failpoints
H3
90
9
B6
clock robustness
H1
45
10
H4
seeded invariant test I1 to I10
H1
90
11
B2
validator mutation tests
none
45
12
B3
config error catalogue
B2
30
13
H10
NDJSON export
H4
30
14
H6
backup and restore via VACUUM INTO
H3
60
15
H7
hboard doctor
H6
60
16
B5
hboard status
H7
30
17
H8
untrusted text, CSP, CSRF hardening
C12
90
18
B4
full UI journey test
C12, H8
60
19
H9
THREAT_MODEL.md
H8
30
20
H11
--version and CHANGELOG
none
30
21
B8
token lifecycle
H5
60
22
N1
as defined in prompt 3
H phase done or blocked
60
23
N2
as defined in prompt 3
N1
60
24
N4
as defined in prompt 3
N2
60
25
N3
as defined in prompt 3
N4
60
26
B9
OPERATIONS.md and WORKFLOWS.md
H6, H7
60
27
N10
as defined in prompt 3
N3
30
28
N5
as defined in prompt 3
N10
60
29
N12
as defined in prompt 3
N5
30
30
B10
examples and scripted lifecycle test
B9
45
31
N8
as defined in prompt 3
N12
60
32
N11
as defined in prompt 3
N8
60
33
R1
clean-clone proof, three runs
all above
30
34
R2
test-quality audit and mutation check
R1
60
35
R3
docs proofread against the code
R2
45
36
R4
final report, end tag
R3
30
Rules for reading the table:
• "Needs" is a hard dependency. If a needed item is blocked, skip every item that needs it and say so in the progress file; do not build on a branch that was never merged.
• The H phase keeps its own internal order (H2, H5, H3, H1, H4, H10, H6, H7, H8, H9, H11), which is not numeric. The reason: limits and logging make every later test observable, shutdown makes crash tests clean, and the invariant test needs the crash matrix.
• The size and exact acceptance of an N step come from prompt 3. If an N step turns out larger than L, cut it at the first point where a smaller version is complete, tested and flagged experimental, and write the rest into the report as not done.
• R1 to R4 run last, or earlier if the queue runs dry (section 7, S8). R4 happens at hour 10 at the latest, even if rows above it were skipped.
4 Operating rules for an unattended night
Nobody will answer questions. When the specification is silent, take the smaller and more reversible option, write it down as a numbered decision (DN-1, DN-2, ...) in the progress file, and carry on. Decisions D1 to D10 are never changed; if one looks wrong, say so in the report and still follow it.
The loop for every queue item
1.  Read the item in prompt 3 (or in section 5 of this order). Write five lines in the progress file: files to touch, tests to add, the main risk.
2.  Write the tests first, one per acceptance line. Run them and confirm they fail for the right reason. For a bug, keep the failing output in the commit body.
3.  Implement the smallest change that passes.
4.  Run verify. For anything touching time, threads or processes, run the new tests three times in a row; one failure in three is a flake and counts as a failure.
5.  One commit per item, message <ID>: <summary>, body listing the tests added and the new total. Push to origin/main only after VERIFY OK on that tree. If the push is rejected, git pull --rebase, run verify again, push. Never force.
6.  Tag checkpoint/<ID> and push the tag.
7.  Append one row to docs/OVERNIGHT_PROGRESS.md: UTC time, ID, commit, minutes used, test total, one line on anything surprising. Then the next row.

Branches. H1, H3, H4, H8 and every N step are done on wip/<ID> and fast-forwarded into main only after verify passes. Everything else may go straight to main. A blocked item leaves its wip/<ID> branch pushed.
Blocked protocol. An item is blocked when it passes twice its box, or the same failure survives three different fixes. Then: commit what exists to wip/<ID> and push; write docs/BLOCKED_<ID>.md with what was tried, the last 40 lines of the failing output, your best hypothesis and the decision the owner must take; mark the row blocked; move to the next row that does not need it. Do not come back to a blocked item before R2.
Schema changes. Additive only: new tables, or new columns with defaults, in a new numbered migration. Never edit a migration that already exists. Each migration gets a test that opens a database file produced by the previous version (a fixture under tests/fixtures/, generated by a script that is committed too).
Resource hygiene. These rules exist because a night run fails on small things nobody sees.
• Every test and script runs with a temporary HOME and port 0. Nothing touches the real ~/.hboard or port 7878.
• Every spawned daemon is killed by a drop guard in tests and by trap in scripts. After each verify, pgrep -f hboard must show no process of yours; kill leftovers and count it as a failure of the item that left them.
• Every long command runs under timeout: 900 s for the test suite, 120 s for probes, 30 s for anything else that talks to a process. A hang is a failure.
• One cargo at a time. No sleep over 2 s in tests; use the injected clock.
• Every five items run df -h .. If target/ passes 8 GB, run cargo clean and rebuild. Below 3 GB free, stop condition S4.
• Network: crates.io and GitHub only. No other site, no real LLM, no paid API.
• Randomised tests print their seed on failure and accept HBOARD_SEED.
• A heartbeat line (UTC time, current item) is appended every 30 minutes to target/overnight/heartbeat.log. This file is not committed; the owner can tail it.
5 Backlog B1 to B10 and reserve audits R1 to R4
Each item names its tests. A test with another name is fine; a missing test is not. None of these adds an MCP tool or a dependency. New HTTP routes are owner-only (section 1).
B1 README truth. After C12, remove the "Known bug" block from the README. Add a test that extracts every fenced line starting with hboard  from README.md and docs/*.md, and parses it with the CLI definition (try_parse_from). Add a second check that every relative path in backticks ending in .md, .sh, .fish or .yaml exists. Tests: readme_commands_parse, docs_paths_exist. Prove once, in a scratch copy, that a wrong command makes the first one fail.
B2 Validator mutation tests. A seeded generator (own xorshift, no crate) mutates each shipped workflow and daemon file: drop a key, duplicate a step name, change a value's type, point next at a missing step, create a cycle without a declared loop, empty file, 1 MB file, invalid UTF-8, a byte order mark. The validator must return an error that names the file and the path of the problem, never panic, and finish in under one second per case. 500 mutations per run, seed printed. Tests: validator_never_panics_seeded, validator_errors_name_file_and_path.
B3 Config error catalogue. Give each validator error a stable code, E-CFG-001 and up, at the front of its message; update in the same commit every existing test that matches on message text, and list the changed messages in the report. Add tests/config_errors.rs with at least 25 bad configurations and the expected code for each, and docs/CONFIG_ERRORS.md with cause and fix per code. Test: every_error_code_is_documented (codes found in the source must all appear in the doc, and the reverse).
B4 Full UI journey. One test through a real daemon process and a browser-like client (cookie jar, urlencoded forms, following 303 redirects): wrong password shows an error and is never a 415 or 500; login; empty board; New item through the form; an agent claims and submits through the shim; the approval shows under Needs you; approve through the form; the record advances; release a hold; logout; every protected page now redirects to /login. After H8, also assert the security headers on every page and that record text containing <script> is rendered inert. Tests: ui_full_journey_form_posts, ui_pages_ok_when_logged_in, ui_pages_redirect_when_logged_out.
B5 hboard status. One screen: version, uptime, projects, records per state, open approvals, active holds with reason, active leases with holder and age, last sweeper run, database size, schema version. --json for scripts. Reads the new owner-only route /v1/status, authenticating with ~/.hboard/ui-secret. Exit 0 when healthy, 2 when the daemon is unreachable, with one line saying how to start it. Tests: status_json_shape, status_unreachable_exit_2, status_counts_match_board.
B6 Clock robustness. With the injected clock, pin and test: a backward jump (no lease extended, no negative duration, no panic); expiry at the exact boundary (decide, then pin: expires_at == now is expired); the sweeper run twice at the same instant changes nothing the second time; cron missed during downtime fires once, not once per missed slot; cron on the 31st and on 29 February; daylight saving if cron supports a time zone, otherwise say in the docs that cron is UTC only. Tests: lease_boundary_pinned, clock_backwards_no_panic, sweeper_idempotent, cron_missed_fires_collapse, cron_month_end_and_leap_day.
B7 Concurrency stress. Eight workers against 200 records through the real call path: every record is claimed exactly once; two simultaneous approvals of the same item give one winner and one typed conflict; two shims with the same role token do not corrupt anything; SQLITE_BUSY never reaches a client (retry inside the daemon, with the busy timeout stated in the config table). Run each test five times in a row. Tests: claim_exactly_once_under_contention, double_approve_one_winner, no_busy_errors_reach_clients.
B8 Token lifecycle. Extend hboard grants (do not rewrite it) with list, rotate <role> and revoke <role>. A revoked or rotated-out token is refused on its next call with a typed error that the shim prints clearly. A lease held by a revoked token is not freed at once: it expires normally, and the docs say so. list never prints a secret. Tests: revoked_token_rejected_next_call, rotated_old_token_rejected_new_accepted, grants_list_never_prints_secret.
B9 Operator docs. docs/OPERATIONS.md: start and stop, a systemd user unit, fish and bash commands, backup and restore (H6), doctor findings and what to do for each (H7), upgrade with migrations, rotating the UI secret, where the logs are. docs/WORKFLOWS.md: authoring guide covering every key, the guard table, loops, holds, and a troubleshooting table of symptom, cause, command. Test: docs_yaml_blocks_validate extracts every YAML block from the docs and passes it through the validator; B1's command check covers the new files too.
B10 Examples. examples/workflows/ with coding-task.yaml, review-only.yaml and research-note.yaml, plus examples/daemon.yaml. Tests: examples_all_validate, and example_review_only_full_lifecycle, which runs a scripted fake agent (no LLM, no network) through the engine for the review-only flow, including one reject loop and one human gate. daemon --check on examples/ is added to verify.
Reserve audits. These are what the night turns into if the queue runs dry, and what it ends with otherwise.
• R1 Clean-clone proof. Clone origin/main into a temporary directory, run cargo test --workspace three times, and report the totals. A flake is fixed, or quarantined with #[ignore = "flaky: <reason>"] and listed in the report; never silent. Repeat the cargo tree dependency proofs and record the output.
• R2 Test-quality audit. Write docs/TEST_MAP.md: for every decision D1 to D10 and every row K1 to K8 of prompt 3, the name of at least one test that pins it. Then mutate the code by hand at least 15 times (remove a guard, flip a comparison, skip an audit event) and record which test fails for each mutation. A mutation that no test catches gets a new test. Restore the code after each mutation.
• R3 Docs against code. For every claim in the README and in docs/: flags, defaults, ports, paths, environment variables, tool names. Check it against the code with grep or by running it. Fix the doc, and list what was wrong.
• R4 Final report (section 8).
6 Checkpoints, progress file and tags
The owner will read three things in the morning: the tags, the progress file and the report. They must agree with each other and with git log.
Tags. checkpoint/start (section 2), checkpoint/gate-ready, checkpoint/<ID> after each merged item, checkpoint/end at hand-off. Tags are lightweight, pushed, and never moved or deleted. To undo an item, git revert its commits on main; do not reset.
docs/OVERNIGHT_PROGRESS.md. Header: start UTC, target end UTC, baseline (HEAD, test total, warnings, fmt and clippy state). Then one table row per item, in the order worked. The row below is an invented example of the format, not a result:
UTC
ID
Commit
Minutes
Tests
Note
22:41
C12
abc1234
38
163
form posts fixed; DN-1 recorded
Below the table, three lists that only grow: Decisions (DN-1, DN-2, ...), Blocked (ID, branch, file) and Surprises. Progress commits (progress: ...) do not need a verify run, since they touch no code; push them with the item they describe or right after.
Heartbeat. The untracked target/overnight/heartbeat.log (section 4) is for a person looking at the machine, not part of the repository.
Hand-off. At hour 10, or when R4 is reached, finish the current item if it needs 15 minutes or less, otherwise park it on wip/<ID> with a BLOCKED_<ID>.md. Then: write docs/OVERNIGHT_REPORT.md (section 8), run verify one last time, push, tag checkpoint/end, push the tag. The last message to the owner is eight lines at most: HEAD, test total, items done, items blocked or skipped, the single most important thing to look at first.
7 Stop conditions
The night ends at hour 10 or at one of these conditions. In every case the state left behind is a green main, the pushed wip/ branches, an up-to-date progress file and the report.
Code
Condition
Action
S1
Baseline is red at start, or section 2 cannot be completed in 30 minutes
Stop. Write the report with what you saw. Change nothing else.
S2
main is red after a push and not fixed within 20 minutes
git revert the offending commits, run verify, push. If still red, stop.
S3
The same failure survives three different fixes, or an item passes twice its box
Blocked protocol (section 4), next item.
S4
Free disk below 3 GB after cargo clean
Stop, hand off.
S5
An item needs a locked step (N6, N7, N9, N13), a new dependency, a secret, a real network service or a paid API
Skip it, write the reason in the progress file, next item.
S6
Prompt 3 and this order contradict each other, or two decisions cannot both hold
Prompt 3 decides what a step does, this order decides sequence and rules. If that does not resolve it, skip the item and record it.
S7
Current time is at or past the target end
Section 6 hand-off.
S8
The queue is exhausted before hour 10
Run R1 to R3 over everything changed. Then run the seeded invariant test (H4) over seeds 1 to 200 (HBOARD_SEED), the validator mutation test with 20 different seeds, and the concurrency tests 20 times each. Fix what they find. Stop early only if two consecutive passes of R1 to R3 find nothing to fix.
S9
Tooling is dead: cargo or git unusable, or pushes failing for 30 minutes
Keep local commits, write the report locally, stop.
8 What you never do tonight, and the final report
Never
• Force-push, rewrite pushed history, move or delete a tag, or git reset --hard anything already pushed.
• Commit or push on a tree where verify did not print VERIFY OK.
• Add a dependency of any kind (crate, dev-dependency, tool pulled by a script), or raise the minimum Rust version. If an item cannot be done without one, skip it under S5.
• Touch the real ~/.hboard, bind port 7878 in a test, or contact any service other than crates.io and GitHub.
• Edit decisions D1 to D10 or the text of prompt 3; unlock N6, N7, N9 or N13; remove an experimental flag; change the default set of 10 MCP tools.
• Choose a licence, publish a crate, create a release or a GitHub Action, change repository settings.
• Edit a migration that was already applied.
• Weaken, delete or loosen an existing test to make something pass. Changing an assertion needs a line in Deviations with the before and after. #[ignore] needs a reason string and a line in the report.
• Write "tested" for anything you did not run, or report a number you did not read from an actual output. The report has a "Not tested" section and it is never empty on honest work.
Final report: docs/OVERNIGHT_REPORT.md
Same seven parts as every report, filled for the whole night, plus a time log and the blocked list.
1.  Done. One table: ID, commit, tests added, minutes. Items merged, items parked on wip/, items skipped.
2.  Evidence. The VERIFY OK line of the last run; the clean-clone totals of R1 (three runs); the cargo tree proofs; daemon --check output; start and end UTC, and elapsed hours.
3.  Test matrix. Per item, the tests added and their layer (unit, engine, HTTP, real process, seeded random).
4.  Not tested. What no test covers, including everything that needs a real agent harness, a second machine or a network other than loopback.
5.  Decisions. Every DN-n, with the reason in one line.
6.  Deviations. Every place you departed from prompt 3 or this order, every changed assertion, every renamed error message (B3), every ignored test.
7.  Next step. The one thing the owner should do first, then the next two.

Then two short additions. Blocked and skipped: ID, reason, branch, BLOCKED_<ID>.md. Owner's first 30 minutes: the commands of the morning check in the lead of this document, run in order, and what each is expected to print.
The field test with real agents (docs/FIELD_TEST.md) is still the owner's, and nothing tonight replaces it. Say so in the report.
