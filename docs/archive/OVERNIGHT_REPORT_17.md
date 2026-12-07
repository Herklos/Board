# Work order 17 overnight report

PL-10 and PL-11 passed the full gate after the checkout reused the generated
UI bundle from WO-16. The tracked app files and existing assertions are unchanged.

## Design

- Core defines an immutable revision contract and adapter capabilities. Its
  digest uses the existing SHA-256 dependency with a versioned, recursively
  key-sorted JSON encoding of the Markdown body and typed JSON fields.
  The existing `serde_json` dependency enables `float_roundtrip` so numeric
  fields survive storage with the same digest. The lockfile is unchanged.
- SQLite migration 8 adds the current pointer columns, staged content,
  approved and published revisions, and the publish outbox. The existing
  gate decision transaction commits approval, the new pointer, the mirror
  row, and the outbox job together.
- The sweeper gets time and adapter lookup from its caller. A failed
  publication records the error and backs off from one second up to one
  hour. Replays use the same immutable revision IDs and payload.
- The v7 upgrade fixture preserves the legacy record and leaves its content
  pointer empty. The automatic `board.db.pre-v7.bak` retains schema 7 and
  the legacy record. The fixture verifies the snapshot predates the outbox.

## Follow-on integration

Production workflows will need to stage their reviewed proposal against the
pending gate before presenting it to the owner. The publisher interface
supports caller-supplied adapter lookup and scheduling. Adapter routing and
daemon scheduling are deferred to their integration work. Adapters need
idempotent writes because a crash between a successful publish and its
outbox update permits a replay.

## Rebase and verification

The placeholder build failed because `s1_app.rs` expected `/login` and the
server returned `/app/?project=default`. Reusing WO-16’s generated bundle in
ignored `app/dist` exercised the full bundle, with matching app sources.
The rebase onto WO-16 conflicted in `docs/DECISIONS.md` only. Both decisions
were kept, with content publication renumbered to DN-46. The final rebase
picked up only plan documentation changes.

All six focused tests passed, including digest vectors, SQLite conformance,
tamper detection, the v7 fixture, outage retry, and post-commit crash recovery.

```text
== build + cargo test --workspace
   tests: 368 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 330 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 698 tests (default 368 + failpoint 330)
```
