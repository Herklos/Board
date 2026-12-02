# CRASH MATRIX (H1)

How crash safety is proven: a `failpoints` cargo feature (off in production
builds — `h1_nofailpoints.rs` greps the compiled binary for the
`HBOARD_FAILPOINT` string and must not find it) makes the `failpoint!("name")`
macro call `std::process::abort()` when `HBOARD_FAILPOINT` equals the name.
Each failpoint sits inside a transaction, between the first and the last
write of the move. `http_after_commit` and `content_approval_committed`
run after the engine commits.

`crash_matrix` (crates/hboard/tests/h1_crash.rs) runs one scenario per
failpoint: spawn the real daemon with the failpoint set, drive
file → join → claim → request_approval → decide → claim → submit →
verify (or wait for the sweeper) until the process aborts, restart a clean
daemon on the same database, then assert `PRAGMA integrity_check` = ok, the
H4 invariants (`hboard_core::testing::check_invariants`) hold, and a retry of
the aborted call with the same idempotency key leaves exactly one effect.
`sigkill_at_random_times` does 20 seeded runs (`HBOARD_SEED`) with SIGKILL at
a random delay and the same assertions.

| Failpoint | Where | Expected state after the crash | Test |
|---|---|---|---|
| `file_mid` | file_record_inner, after create_record | tx rolled back: no record, no run, no step | crash_matrix |
| `start_run_mid` | start_run_inner, after create_step | tx rolled back: no record/run/step | crash_matrix |
| `claim_next_mid` | claim_next_inner, after update_step | tx rolled back: step still queued, no freeze | crash_matrix |
| `ask_mid` | ask_inner, after create_question | tx rolled back: no question row; retry of the same key writes one ask | crash_matrix |
| `submit_mid` | submit_inner, after update_step | tx rolled back: step still leased | crash_matrix |
| `request_approval_mid` | request_approval_inner, after create_approval | tx rolled back: no approval, step still leased | crash_matrix |
| `decide_mid` | decide_approval_inner, after update_approval | tx rolled back: approval still pending | crash_matrix |
| `verify_mid` | verify_inner, after create_verdict | tx rolled back: no verdict, step still leased | crash_matrix |
| `tick_mid` | tick's sweep transaction, after update_step | tx rolled back: step still leased; re-sweep after restart writes exactly one sweep event (deterministic key) | crash_matrix |
| `http_after_commit` | call_tool, after commit, before the response | committed: retry is an idempotent replay with exactly one effect | crash_matrix |
| `content_approval_committed` | decide_approval, after the content transaction commits | approval, record pointer and mirror persist, with one pending publish outbox job | approval_commit_crash_keeps_pending_publication |

Known asymmetry: the HTTP decide key is per request since B7, so a retried
decide after an after-commit crash answers `409 already_decided` instead of
replaying; both outcomes are asserted to leave exactly one decision.

Not tested here: a crash of a real harness, a second machine, or a live
tailnet — see docs/FIELD_TEST.md (owner's run).
