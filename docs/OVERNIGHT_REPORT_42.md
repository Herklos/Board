# Overnight verification 42

The base was `0d8b2f23b9e6ec6e9b02a6616d7fe985341b7e02`, the expected
`origin/main` head. The change addresses the background readiness race
recorded in [Overnight verification 41](OVERNIGHT_REPORT_41.md).

## Readiness regression

`cargo test -p hboard --bin hboard readiness_tests` exited 101 against the
old scanner with 2 passing and 4 failing. In particular, a valid readiness
line immediately after a JSON record returned no address. With the fix,
the same command exited 0 with 6 passing. Coverage includes a clean line,
concatenated JSON, an escaped quote and a valid-looking marker inside a JSON
string, an invalid address, an offset beyond the log, and the last valid
match among several markers, including IPv6.

## Other readers

- `scripts/verify.sh` uses the line prefix on stdout redirected to its own
  file. It redirects stderr separately.
- `scripts/spikes/opencode/probe.py` combines the two streams and already
  searches for a substring anywhere in the file.
- The first-line readers and target-local daemon helpers below read stdout
  separately from diagnostics.

  - `crates/hboard/tests/b5_status.rs`
  - `crates/hboard/tests/b8_tokens.rs`
  - `crates/hboard/tests/daemon_process.rs`
  - `crates/hboard/tests/e2e_abuse.rs`
  - `crates/hboard/tests/e2e_auth_matrix.rs`
  - `crates/hboard/tests/e2e_concurrency.rs`
  - `crates/hboard/tests/e2e_faults.rs`
  - `crates/hboard/tests/e2e_pairing.rs`
  - `crates/hboard/tests/e2e_shim_cli.rs`
  - `crates/hboard/tests/e2e_solo_day.rs`
  - `crates/hboard/tests/e2e_time_shutdown.rs`
  - `crates/hboard/tests/e2e_volume.rs`
  - `crates/hboard/tests/h1_crash.rs`
  - `crates/hboard/tests/h3_shutdown.rs`
  - `crates/hboard/tests/n3_questions.rs`
  - `crates/hboard/tests/pl96_domains.rs`
  - `crates/hboard/tests/s1_app.rs`
  - `crates/hboard/tests/s3_enroll.rs`
  - `crates/hboard/tests/s5_pair.rs`
  - `crates/hboard/tests/w4_wildcard.rs`
  - `crates/hboard/tests/wo22_work_loop.rs`
  - `crates/hboard/tests/wo26_needs_you.rs`
  - `crates/hboard/tests/wo28_timing.rs`
  - `crates/hboard/tests/wo30_landing.rs`
  - `crates/hboard/tests/wo32_harness_hooks.rs`
  - `crates/hboard/tests/wo37_daemon.rs`

- `crates/hboard/tests/wo22_work_loop.rs` also reads the structured log to
  check for canaries. `crates/hboard/tests/s2_up.rs` checks the combined log
  file's existence. Tests in `crates/hboard/tests/s1_app.rs`,
  `crates/hboard/tests/s2_up.rs`, and `crates/hboard/tests/s4_peer.rs`
  check the readiness phrase is absent in failure output.
- The `start_background` exit and timeout paths in
  `crates/hboard/src/main.rs` show the log tail for diagnostics.
  The packaging helper in `crates/hboard/tests/n7_packaging.rs` resolves
  readiness using daemon address metadata.

The combined-log prefix assumption was confined to the production scanner.

## Restart stress test

The first post-scanner-fix loop ran
`cargo test -p hboard --test w13_first_run` ten times with 13 passing per run.
Run 11 stopped the loop with exit 101 and 12 passing. The foreign-listener
test reported the generic HTTP request error and exit 1 where it expected
exit 3. Both supervised restarts passed. A separate diagnostic loop with
socket read logging completed 60 runs without the intermittent failure.

A local loopback reproduction delayed the client request by 75 ms. The
accepted socket returned macOS errno 35 (`WouldBlock`) in about 14 μs even
with the 200 ms read timeout. Explicitly putting the accepted socket in
blocking mode let the same read succeed in about 76 ms. The fixture now
sets the accepted socket to blocking mode before applying its read timeout.
The listening socket remains nonblocking so the test can shut it down.

After that fixture fix, all 60 consecutive invocations exited 0 with
13 passing tests each, for 780 passing, zero failing and zero ignored.
Full output was retained for both stress runs.

## Launchd environment

`launchctl print gui/$(id -u)` exited 0 and showed `gui/501`, `type = login`
and `session = Aqua`. A temporary, uniquely labeled launchd plist for
`/usr/bin/true` passed `plutil -lint` (exit 0). Bootstrapping that same
fixture into the GUI domain under the test sandbox returned
`Bootstrap failed: 5: Input/output error` (exit 5). Outside the sandbox the
bootstrap and subsequent bootout each exited 0. This reproduces the
bootstrap failure through the environment while the GUI domain exists.
The previous packaging test output also included an empty roles
configuration diagnostic. The real packaging test was skipped in both
sweeps and its end-to-end behavior outside the sandbox was unverified.

## Gate results

The gate was run stage by stage with temporary homes, outbound and bind
access to port 7878 blocked, and the real home’s HBoard directory blocked.

The workspace and failpoint sweeps each skipped only
`n7_packaging::launchd_restarts_the_daemon_it_started`. Test counts are
passed / failed / ignored / skipped.

| Command or stage | Exit | Counts or result |
| --- | ---: | --- |
| Initial check for leftover s2_up binary copies | 0 | 0 directories |
| `timeout 900 cargo test --workspace -- --skip launchd_restarts_the_daemon_it_started` | 0 | 667 / 0 / 2 / 1 |
| `timeout 900 cargo test -p hboard --features failpoints -- --skip launchd_restarts_the_daemon_it_started` | 0 | 575 / 0 / 2 / 1 |
| `cargo fmt --check` | 0 | Clean |
| `timeout 900 cargo clippy --workspace --all-targets -- -D warnings` | 0 | Clean |
| `timeout 900 cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` | 0 | Clean |
| Dependency-rule stage in `scripts/verify.sh` | 0 | All direct and transitive checks passed |
| `cargo tree -p hboard-core -e normal --depth 1` | 0 | 0 direct rusqlite matches |
| `cargo tree -p hboard-mcp -e normal --depth 1` | 0 | 0 direct rusqlite matches |
| `cargo tree -p hboard -e normal --depth 1` | 0 | 0 direct rusqlite matches |
| `cargo tree -p hboard-sqlite -e normal --depth 1` | 0 | 1 direct rusqlite match |
| `cargo tree -p hboard-core -e normal` | 0 | 0 prohibited dependencies |
| `cargo tree -p hboard-mcp -e normal` | 0 | 0 prohibited dependencies |
| `"$BIN" daemon --check` | 0 | Reported a project and ended with ok |
| `"$BIN" daemon` and `timeout 120 bash scripts/probe-shim.sh "$BIN"` | 0 | Ephemeral readiness and 6 shim checks passed |
| Daemon cleanup check using `pgrep -f "$BIN daemon"` | 0 | 0 matching PIDs |
| Final check for leftover s2_up binary copies | 0 | 0 directories |

The manual gate is green except for the named launchd packaging test,
with 1242 passing across both sweeps.
The separate `cargo fmt --all -- --check` also exited 0.
The dedicated `cargo test -p hboard --test b1_readme` check passed all four
tests, including the repository path checks.
