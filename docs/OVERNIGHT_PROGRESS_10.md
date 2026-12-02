# Work order 10 progress

Base `61be4928c2ddc3eb29aa58e7aba74be03a545882` (`origin/main`).
Start UTC 2026-12-02T11:40:00Z.

The owner re-ran this base before the order: `VERIFY OK 686`, UI gate 52, and the native Pair, login and `/legacy` buttons return 303 in Chrome.

W10-1 clears a record hold inside the same transaction as reopen and withdraw, and writes the `release` event release already writes (`held: false`). The closing event carries no idempotency key, so the caller's key stays on the reopen or withdraw event (the events table allows one row per key, and I4 counts keyed events).

- Files: `crates/hboard-core/src/engine/machine.rs`, `crates/hboard-core/src/testing.rs`, `crates/hboard/tests/invariants.rs`, `crates/hboard/tests/m3.rs`, `crates/hboard/tests/c9_web.rs`.
- Tests: store reopen/withdraw, HTTP needs-you plus a two-client reopen, invariant I11.
- Risk: a second event that reuses the caller's key fails the unique index and makes the idempotent replay return the hold event instead of the action.

W10-2 reorders only the `approvals` array of `GET /v1/needs-you`. Past `approval_reminder_hours` (the daemon reminder threshold, measured on `approvals.created_at`) first, oldest first; the rest newest first; equal timestamps break ties by id. Holds and the other sections stay in store order.

W10-3 answers `GET /pair?code=...` with 303 to `/pair` after the code checks out, and carries the code in a `hboard_pair` cookie (`HttpOnly`, `SameSite=Strict`, `Path=/pair`, `Max-Age=300`, `Secure` when the UI cookie is). The confirmation form keeps the code in a hidden field. `POST /pair` deletes the cookie. No script. Invalid codes still answer on the original URL and do not set the cookie.

Gate on `99aaf96` did not print `VERIFY OK`. `up_exit_1_on_corrupt_daemon_yaml` got exit 3 while pid 1304 listened on `127.0.0.1:7878`. Nothing was pushed at that point.

W11-1 (`bc0e70d`) aims that test at a dropped `127.0.0.1:0` port through `HBOARD_URL`. `bash scripts/verify.sh` then printed `VERIFY OK 694 tests (default 364 + failpoint 330)`. `bash scripts/e2e.sh` printed `E2E OK (temp entries newer than the marker 0 -> 0)`. Pid 1304 stayed on `127.0.0.1:7878` for both. The report is `docs/OVERNIGHT_REPORT_10.md`.
