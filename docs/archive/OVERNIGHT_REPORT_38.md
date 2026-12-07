# WO-28b Owner settings compatibility

The owner-only settings endpoint again reports the configured public URL,
data directory, daemon config path, project config and database paths, and
the roles library path. Paths are canonicalized and confined to the daemon
data directory. Timing entries still report saved and running values and
pending restart state. See [the settings contract](../SETTINGS_UI_CONTRACT.md)
and [DN-114](../DECISIONS.md#dn-114--preserve-owner-settings-metadata-alongside-timing).

The daemon integration tests verify the owner fields alongside timing and
check redaction in the timing response, audit and request rows, override
rows, and database file. The four former SQLite CLI tests passed with
`PATH=/nonexistent` using the existing bundled SQLite adapter.

## Rust gate

`cargo fmt --all -- --check` passed.

```text
== build + cargo test --workspace
   tests: 623 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 549 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 1172 tests (default 623 + failpoint 549)
```
