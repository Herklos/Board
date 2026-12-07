# N7 follow-up: packaging tests compile on Linux

`crates/hboard/tests/n7_packaging.rs` failed to build on non-macOS hosts because helpers used only by `launchd_restarts_the_daemon_it_started` were still compiled under `[workspace.lints.rust] warnings = "deny"`. Those helpers are now behind the same `#[cfg(target_os = "macos")]` as the launchd test. `Layout.token` is macOS-only for the same reason. `real_home_snapshot` stays shared with the cross-platform tests that use it.

No migration. No change to `up`, `restart`, `stop`, `enroll`, or `launch`. DN-87 through DN-90 stay as written. No new DN number.

## Other macOS-only shapes

`rg` over `crates/` for `cfg(target_os = "macos")` finds only this file. `n3_questions.rs` and the PL-32 product tests do not gate helpers behind a macOS-only test.

## systemd runtime

`systemd-run --user`, `systemctl --user`, and `systemd-analyze` were absent in the Linux container used for the gate. `systemd_unit_lints_when_systemd_analyze_exists` was left as it is.

## paste into app/docs/UI_API_REQUESTS.md

none

## Evidence

### macOS host

Host: Darwin arm64 (`uname -sm`).

```text
$ cargo test -p hboard --test n7_packaging -- --nocapture
running 20 tests
...
test launchd_restarts_the_daemon_it_started ... ok
test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 13.42s

$ cargo fmt --all -- --check
$ cargo clippy --workspace --all-targets -- -D warnings
$ cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
$ bash scripts/verify.sh
== build + cargo test --workspace
   tests: 519 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 451 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 970 tests (default 519 + failpoint 451)
```

### Linux container

Host: Docker `rust:1.91-bookworm` on the Mac Docker engine, non-root `builder` uid 1000, with fish installed. Inside the container: `Linux aarch64` (`uname -sm`). Toolchain 1.100.1 from `rust-toolchain.toml`.

```text
$ cargo test -p hboard --test n7_packaging -- --nocapture
running 19 tests
...
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.98s

$ cargo fmt --all -- --check
$ cargo clippy --workspace --all-targets -- -D warnings
$ cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
$ bash scripts/verify.sh
== build + cargo test --workspace
   tests: 518 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 450 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 968 tests (default 518 + failpoint 450)
```

The one missing default test versus macOS is `launchd_restarts_the_daemon_it_started`.
