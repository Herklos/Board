# WO-30b — Landing proof on the exact tree

The implementation is `c02b3fc`. This order cherry-picked the original
WIP (`333f8b7`) onto `21fa82e`, which includes WO-27 and WO-29. Schema
version stays 12. DN-108 records the proof, grant and conflict decisions.

## Differences from the WIP

- The WIP asked the caller for a trunk on `landing_record` and defaulted
  to main. The public proof uses the project's configured trunk.
  Acquisition also defaults to that trunk when the caller omits it.
- The WIP applied SHA validation to conflicts. Conflicts now skip proof
  validation and Git and still require an unexpired lease on the
  configured trunk. The session must have the role named on the pinned
  workflow's land entry.
- The WIP checked Git before the lease or idempotency key. A stored
  result now replays first. New proofs check the live lease before Git
  without renewing activity. The write transaction checks the lease again
  and records the result and releases the lease together.
- The WIP checked the hex shape but did not check the repository's hash
  format or the object type. The proof checks full width for that format
  and requires a commit. Git ignores replacement objects and disables
  lazy fetch and transport protocols. The HTTP handler runs blocking Git
  work outside the async executor's worker threads.
- The WIP had no role grant path. Experimental landing is explicitly
  granted by the `land` capability, which the daemon also enforces.
  The MCP schema, both shim probes and the mirrored verification skills
  describe the new proof. The usual experimental tool counts stay the same.
- The WIP left the test, threat model and conformance documentation
  incomplete. K8-land now points to the implementation. The README
  documentation-path gate also caught shorthand and missing local launch
  paths in the roadmap. The roadmap now links to existing artifacts.

## Tests preserved and extended

| Original coverage | Evidence |
| --- | --- |
| `landing_lease_serializes_second_landing` | M4 still proves exclusivity and expiry. `landing_records_exact_tree` proves that recording releases the lease and a different session can acquire it for another record. `racing_sessions_get_only_one_lease` starts two concurrent acquisitions. |
| `full_pipeline_file_build_verify_land` | M4 still checks filing, claim, submit and acceptance on a flow without land. `landing_records_exact_tree` and `full_pipeline_lands_on_the_real_repository` run the pipeline with a land entry and check landed status and the recorded SHA. The real-daemon round trip checks the final state over the public API on a non-default trunk. |
| C2 `landing_record` case | The fixture uses a real Git repository and a landed proof again. Its write-failure loop checks snapshot equality on rollback, successful retry, identical replay and one keyed event. |

The specified exact-tree, wrong-tree, unreachable-SHA, invalid-SHA,
conflict, exclusive-lease and three-conflict hold tests all run against
temporary Git repositories. The invalid-SHA case covers HEAD, main and
an abbreviated commit. The unreachable case includes a commit on
another branch. The lease test refuses an expired lease. The conflict
case verifies literal markup and control characters from 100 KiB of input
in the bounded `read_item` failure. The timeout test blocks real Git on
a temporary repository FIFO and checks the refusal, unchanged step and
lease, and absence of an event. Replay also works after the lease is
released and when the retried body differs.

## Gate on macOS

- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` passed.
- `cargo test --workspace` passed with 564 passed, 0 failed and 2 ignored.
- `bash scripts/verify.sh` printed `VERIFY OK 1060 tests (default 564 + failpoint 496)`. Its daemon configuration, shim and cleanup checks passed.
- `fish scripts/probe-shim.fish target/debug/hboard` printed six PASS lines and no failures.

The first packaging run embedded the placeholder app and doctor therefore
warned during the launchd test. Built the real bundle in the Rust
worktree with `bash app/scripts/build.sh`, using its own tracked UI sources
and the existing pinned Exact tooling. The launchd check then passed.
