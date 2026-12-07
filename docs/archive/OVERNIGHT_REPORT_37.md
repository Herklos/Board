# WO-28 Owner timing settings

DN-113 records the restart policy. The [settings UI contract](../SETTINGS_UI_CONTRACT.md)
lists the editable keys, validation codes and saved and running values.
The [test matrix](../TEST_MATRIX.md) records real-daemon coverage of writes,
reset, replay, authorization, lease renewal, timed consumers, diagnostics
and redaction.

The settings endpoint omits filesystem paths and the configured public
URL. Its listen address remains available. The audit rows store numeric
timing changes, and the request table stores hashes for idempotent replay.
The device idle check also runs when a session is looked up in SQLite
after a cache miss, so an expired session stays expired on retry.

## Rust gate

`cargo fmt --all -- --check` passed. The full gate reported the following.

```text
== build + cargo test --workspace
   tests: 622 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 548 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 1170 tests (default 622 + failpoint 548)
```

## Real daemon

A disposable daemon started with a 120-minute builder lease. An owner PATCH
saved 17 minutes, then the daemon restarted against the same databases.

```text
before-restart: 120 minute lease (2026-12-04T18:33:21Z)
PATCH 200 {"ok": true}
audit: local-ui lease_build_minutes 120 17
before restart: {"editable": true, "max": 10080, "min": 1, "restart_required": true, "running_value": 120, "source": "app", "unit": "minutes", "value": 17}
after restart: {"editable": true, "max": 10080, "min": 1, "restart_required": false, "running_value": 17, "source": "app", "unit": "minutes", "value": 17}
existing lease expiry preserved: 2026-12-04T18:33:21Z
after-restart: 17 minute lease (2026-12-04T16:50:21Z)
existing lease renewed for its original 120 minutes
doctor exit 1: warn timing override lease_build_minutes = 17 (file/default 120) -- review owner timing settings
```
