# WO-33 — Owner questions and pass-up context

Implementation commit `a62ef87`. The app-facing answers are in the
existing API requests section. No UI code changed.

## Contract

- **N3-1.** Owner record detail returns all four question states with the
  existing role-read row shape. For example, an open question is
  `{"id":"q-1","project":"default","record_id":"default#1","step_id":"step-1","asked_by_session":"sess-1","state":"open","question":"Which file?","answer":null,"answered_by":null,"created_at":"2026-01-01T00:00:00Z","answered_at":null}`
  inside `questions`. The array is omitted for a record with no questions.
  Role `read_item` omits open questions and other roles' questions.
- **N3-2.** A passed inbox item adds `"pass_up_note":"The check needs a path."`
  when the cleaned note is nonempty. The 2 KiB pre-clean limit is
  retained. Control characters are removed, surrounding whitespace is
  trimmed, and markup remains literal text. The note stays out of role
  reads and event payloads.
- **N3-3.** A passed inbox item adds `"asked_by_role":"builder"` from the
  role captured when the session asked. Migration 13 adds two nullable
  columns to the question row and backfills asker roles from existing
  sessions. When an old session was already missing, the role stays
  absent. The migration keeps the original row, with the usual pre-v12
  backup. Role capture and pass-up are written with their question updates.
- **N3-4.** Retained the existing HTTP 200 success response for both
  same-text and different-text replay. For example,
  `{"ok":true,"question_id":"q-1","step_id":"step-1","record_id":"default#1","state":"answered","answer":"src/lib.rs","answered_by":"person","answered_at":"2026-01-01T00:01:00Z"}`.
  The merged app compares the answer and refreshes the inbox only through
  the success branch for this case. A new 409 would instead render the
  generic error and leave the question list stale. Withdrawn questions
  continue to return HTTP 409 `wrong_state`.

## Verification

The N3 suite exercises all owner states, open and cross-role filtering,
plain hostile text, refusal of a note over 2 KiB including a 100 KiB
hostile value, shape and key order, same-text replay, different-text
replay, and withdrawn refusal. A real daemon runs ask, pass with a note,
owner answer, then both role and owner readback. The v12 SQLite fixture
verifies the pre-upgrade backup and reads the backfilled role after the
session is removed.

## Rust gate

- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` passed.
- `cargo test --workspace` passed, 579 tests, 0 failures, 2 ignored.
- `bash scripts/verify.sh` printed `VERIFY OK 1089 tests (default 579 + failpoint 510)`.

The first full-script run overlapped another macOS gate using the same
launchd test label. The retry passed with the packaging test intact.
