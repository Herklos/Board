# Work order 35: WO-27 regression coverage

Tests and documentation only. No API or schema changes.

## Proposed document drift

A second public edit cannot advance the approved pointer underneath an open gate: edits go through the same review and approval path, and deciding the gate closes it. The document projection calls a document `drifted` when the published digest disagrees with the approved pointer, not when a second approval advances that pointer. The test captures an edit at gate open, injects a different published digest for the approved revision through the store, and checks that the HTTP response reports `drifted`, retains the approved body, and returns the same captured `proposed` object.

## Planning diff read failure

`planning_pm_diff` returns `None` when a store read fails. The test proves a captured planning proposal yields a diff with a healthy store, then forces its staged-proposal read to fail and asserts `None`. The approval projection omits `pm_diff`, so clients cannot distinguish a failed read from a missing diff.

The owner can keep omission, preserving the current contract, or represent a read failure as `pm_diff: null` while continuing to omit the field when no diff applies or no proposal exists. I recommend the latter, following DN-104's `stuck_sessions: null`: an owner should be able to tell that review evidence is unavailable before deciding. It would require updating clients that assume an optional string. This order makes no such change.

## Verification

Both named tests passed, as did workspace formatting and both Clippy passes. The original workspace run found a stale script path in the roadmap (fixed on main in `214a09c`), a launchd packaging test that requires a built UI bundle, and a restart test whose HTTP probe failed before it could classify the listener. The UI bundle was built in the rebased WO-35 worktree before rerunning the gate.

The isolated `w13_first_run::restart_refuses_a_non_hboard_listener` run printed `test restart_refuses_a_non_hboard_listener ... ok` and `1 passed; 0 failed` on both rebased WO-35 and a clean checkout of `214a09c`. The earlier probe failure did not reproduce in isolation.

With the built UI bundle, `bash scripts/verify.sh` passed: 583 workspace tests and 513 failpoint tests, plus formatting, both Clippy passes, dependency checks, and daemon and shim probes.
