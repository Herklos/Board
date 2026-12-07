# WO-I1 — Name the attach session adapter

PL-81 names the existing owner-started MCP connection `attach`. DN-111
records the distinction between the session adapter, the harness program and
the SQLite storage adapter. The session derives the value in memory.

The owner confirmed the wire placement after checking the actual response.
The previous order was `loop`, then `machine`. The new key goes between them.
The per-project route emits the field and the all-projects route retains its
previous response shape.

## Quality gate

The landing base was `01453e1`, fetched from `origin/main`. The first
workspace run hit the launchd packaging test because this checkout had a
placeholder UI bundle. The rerun used the existing ignored build artifact
from the main checkout, whose UI sources and build configuration matched the landing tree.

A series of full-gate attempts overlapped a launchd packaging test in the main
checkout and stopped at its shared service label. An interrupted attempt
left its own temporary launchd job, which was unloaded before the final
run. The successful run used the same script and test settings.

```text
$ cargo fmt --all -- --check
[exit 0, no output]
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.04s
$ cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.41s
$ cargo test --workspace
581 passed, 0 failed, 2 ignored (summed from the test summaries)
$ bash scripts/verify.sh
== build + cargo test --workspace
   tests: 581 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 511 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 1092 tests (default 581 + failpoint 511)
```

## Real daemon

Started a daemon with a temporary home and project on `127.0.0.1:0`.
Enrolled a builder and joined one Codex session through `POST /v1/call/join`.
The owner used curl to read both routes. The daemon was stopped and the
temporary files were removed. The responses below omit credentials.

`GET /v1/agents?project=default` session object

```json
{
  "harness": "codex",
  "health": "active",
  "id": "sess-2145ee542fc79c38",
  "last_seen_at": "2026-12-03T22:05:44Z",
  "loop": {
    "continues": 0,
    "idle_used_secs": 0,
    "reason": "",
    "state": "working",
    "tasks": 0
  },
  "session_adapter": "attach",
  "machine": "pl81-probe",
  "model": "gpt-5",
  "model_family": "openai",
  "started_at": "2026-12-03T22:05:44Z"
}
```

`GET /v1/settings` storage projection from `projects[0]`

```json
{
  "name": "default",
  "engine_adapter": "sqlite",
  "content_routing": [
    {
      "adapter": "sqlite",
      "capabilities": [
        "durable_write",
        "markdown_body",
        "typed_links",
        "revision_history"
      ],
      "group": "default"
    }
  ]
}
```

The settings handler and storage projection are identical to the landing base.
The probe also checked that the full settings response had no
`session_adapter` key.

## Changed files

`git diff origin/main --stat` for the implementation and documentation, plus this report.

```text
 README.md                                        |   4 ++
 crates/hboard-core/src/engine/mod.rs             |   1 +
 crates/hboard-core/src/engine/session_adapter.rs |  68 ++++++++++++++++++++
 crates/hboard-core/src/store/mod.rs              |   9 +++
 crates/hboard/src/api/owner_info.rs              | 145 ++++++++++++++++++++++++++-----------------
 crates/hboard/tests/owner_info.rs                | 102 +++++++++++++++++++++++++++++-
 docs/ARCHITECTURE.md                             |   4 +-
 docs/CONFORMANCE.md                              |   6 ++
 docs/DECISIONS.md                                |  10 +++
 docs/TEST_MATRIX.md                              |   1 +
 10 files changed, 290 insertions(+), 60 deletions(-)
```

## paste into app/docs/UI_API_REQUESTS.md

**PL-81 · Session adapter.** In `GET /v1/agents?project=default`, each
session previously serialized `"loop": {...}, "machine": "..."`. It now
serializes `"loop": {...}, "session_adapter": "attach", "machine": "..."`.
The field is always `"attach"` today. No UI change is requested in this order.
