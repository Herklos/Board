# WO-37 Agent telemetry and role text editing

Daemon only. `app/` is untouched. Contract for the UI order:
[the agent telemetry contract](../AGENT_TELEMETRY_CONTRACT.md). Decisions:
[DN-115](../DECISIONS.md#dn-115--presence-history-usage-counters-and-host-details-are-advisory-telemetry)
and [DN-116](../DECISIONS.md#dn-116--owner-role-text-overrides-live-in-the-settings-database).

## What was built

1. Presence history. Migration 14 `session_presence`. Events are written at
   join, by the existing sweeper pass, at startup, and inside the transaction
   that already stamps `last_call_at`. `uptime` on every identity.
2. Usage counters. Migration 15. Calls are counted in memory against a fixed
   tool list and flushed by the sweeper, by the agents endpoints and at
   shutdown. `usage` and `tokens` on identities, `calls` and `tokens` on
   sessions. Departures from the order, both in DN-115: counts are not
   flushed in the call's own transaction (that would add a write to every
   call), and the rollup is hourly so `calls_24h` is a rolling window.
3. Host details. Migration 16. `os`, `arch`, `harness_version` on sessions and
   machines. No addresses stored.
4. Role text. `GET` and `PATCH /v1/roles/{name}`; `title` and `description`
   only; stored in `settings.db`; response says `restart_required: false`.
5. Tests and docs: this report, the contract, DN-115, DN-116, threat model
   row 21 and the role-write section.

## Existing test changed

`owner_info::joined_sessions_expose_attach_in_wire_order` pinned the exact
key set of a session and asserted the object as one contiguous string. It now
asserts that the original keys keep their names, values and wire order as the
start of the object, and that the object may have more keys. New session keys
come after `started_at`.

## Rust gate

Run in a sandbox with 4 to 8 GB of free disk and one shared target directory.
`cargo test --workspace` could not link every test binary at once ("No space
left on device"), so each test target was run on its own and its binary
deleted afterwards. The totals below are the sum over all targets, including
unit tests, binaries and doc tests.

```text
cargo fmt --all -- --check                                     ok
cargo clippy --workspace --all-targets -- -D warnings          ok
cargo clippy -p hboard --all-targets --features failpoints
  -- -D warnings                                               ok
cargo test (all targets, one by one)   619 passed, 13 failed
cargo test -p hboard --features failpoints
  (all targets, one by one)            551 passed, 13 failed
verify.sh from "dependency rules" to its end                   TAIL_OK
```

The 13 failures are the sandbox, not this change, and are the same 13 in both
passes: 12 in `n7_packaging` (the baseline fails identically) and
`w13_first_run::enroll_prints_bash_and_fish_and_launch_hides_the_token`, which
runs `fish -n` and there is no `fish` binary. There is no `sqlite3` CLI either;
no test of this change needs it. `scripts/verify.sh` itself stops at its first
step on the `n7_packaging` failures, so its remaining steps (dependency rules,
`daemon --check` on the shipped example, `scripts/probe-shim.sh` against a throwaway
daemon, leftover checks) were run from a copy of the script that starts at
`dependency rules` and points at the built binary.

New tests: `wo37_telemetry.rs` (9), `wo37_daemon.rs` (5 real-daemon tests),
unit tests in `engine/telemetry.rs` (10), `api/roles.rs` (2) and
`hboard-sqlite/src/settings.rs` (1).

## One real-daemon run

Temporary `HOME`, built `hboard daemon`, two builder tokens (`laptop`,
`server`), both joined (the laptop with `os`, `arch`, `harness_version` and
tokens), three `list_items` calls from the laptop and one from the server,
then `kill -9` of the daemon and a restart, then one more laptop call.
Times are UTC.

```text
BEFORE restart:
  builder-laptop up_now=True  up_secs_24h=6 intervals=[(18:28:52, open)] calls_7d=4
     by_tool={join: 1, list_items: 3} tokens={input: 900, output: 100}
     machine={name: laptop, os: Linux 6.8, arch: x86_64, harness_version: 2.1.0}
  builder-server up_now=True  up_secs_24h=6 intervals=[(18:28:52, open)] calls_7d=2
     by_tool={join: 1, list_items: 1} tokens=None
     machine={name: server, os: Darwin 24, arch: arm64}
AFTER restart (no harness call yet):
  builder-laptop up_now=False up_secs_24h=2 intervals=[(18:28:52, 18:28:54)] calls_7d=4 ...
  builder-server up_now=False up_secs_24h=2 intervals=[(18:28:52, 18:28:54)] calls_7d=2 ...
AFTER laptop reconnects:
  builder-laptop up_now=True  up_secs_24h=2 intervals=[(18:28:52, 18:28:54), (18:29:01, open)] calls_7d=5
  builder-server up_now=False up_secs_24h=2 intervals=[(18:28:52, 18:28:54)] calls_7d=2
```

The restart closes both intervals at each session's last call (18:28:54), not
at the restart. Counts survive the kill because the agents read before it
flushed them. The server never reported tokens, so its `tokens` key is absent.

Role PATCH, then an attempt on an access field:

```text
PATCH /v1/roles/builder {"title":"Lead builder","description":"Ships the work."}
  -> {ok: true, restart_required: false, title: "Lead builder",
      sources: {title: override, description: override}, tools: [read, write, shell]}
PATCH /v1/roles/builder {"tools":["shell"]}
  -> 422 {"error":{"code":"role_field_not_editable","key":"tools"},"ok":false}
audit rows (role_events):
  ('local-ui', 'builder', 'description', None, 'Ships the work.')
  ('local-ui', 'builder', 'title',       None, 'Lead builder')
```

## Not done

- The branch was not merged to `main`; the reviewer merges. `origin/main` moved
  by one docs-only commit during the work and is merged into the branch, not
  rebased, because the earlier commits were already pushed.
- `left` presence events are not emitted: there is no leave call, so a session
  ends only by going silent.
