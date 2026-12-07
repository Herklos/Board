# Overnight verification 41

Verified PL-96, PL-106, and PL-107 on `63c4a430dfe45d69bdaa51422775f5ce02ffaf2e` in the existing `gate-63c4a43` worktree. Initial `git rev-parse origin/main`, `git fetch origin main`, and the repeat `git rev-parse origin/main` all exited 0 and confirmed the expected base.

The test and probe commands ran with an isolated home. The local sandbox blocked access to the actual home’s `.hboard` and outbound connections to port 7878. The manual daemon bound loopback port 0. No production, test, configuration, permission, or golden-file changes were made.

## Gate results

Counts are passed / failed / ignored. Cargo's default fail-fast behavior means a failed run may cover only part of the test suite.

| Command | Exit | Tests |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | — |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | — |
| `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` | 0 | — |
| `cargo test --workspace`, first interrupted attempt | 143 | 348 / 0 / 2 |
| `cargo test --workspace`, first isolated attempt | Interrupted, exit unrecorded | 120 / 0 / 0 |
| `cargo test --workspace`, corrected isolated attempt | 101 | 347 / 1 / 2 |
| `cargo test -p hboard --features failpoints`, interrupted attempt | Interrupted, exit unrecorded | 37 / 0 / 0 |
| `cargo test --workspace`, fresh standalone attempt | 101 | 24 / 1 / 0 |
| `cargo test -p hboard --features failpoints`, fresh standalone attempt | 101 | 24 / 1 / 0 |
| `bash scripts/verify.sh`, default test stage | 1 | 347 / 1 / 2 |
| `python3 /private/tmp/board-gate-logs/smoke.py` | 0 | Manual daemon and MCP probe |
| `cargo test -p hboard --test b1_readme`, after correcting the report | 0 | 4 / 0 / 0 |
| `cargo test --workspace --no-fail-fast` | 101 | 661 / 1 / 2 |
| `cargo test -p hboard --features failpoints --no-fail-fast` | 101 | 569 / 1 / 2 |
| `cargo test -p hboard --test b1_readme`, final test command | 0 | 4 / 0 / 0 |

The interrupted run's corrected workspace attempt stopped at `n7_packaging::launchd_restarts_the_daemon_it_started` on macOS, with 19 other packaging tests passing. The two fresh standalone runs stopped at `b1_readme::docs_paths_exist` because the draft report formatted a bare file name as a repository path. The report now describes the fixture without that nonexistent path. The full gate reran against the corrected report and halted at the same macOS packaging test. Its diagnostic included an empty roles configuration and `launchctl bootstrap` error 5. The script's failpoint stage, lint stages, dependency checks, and daemon probe were therefore skipped. The standalone lints and real-daemon probe ran separately. Both complete sweeps with `--no-fail-fast` reached all targets and recorded the same single launchd packaging failure.

The gate logs are in `/private/tmp/board-gate-logs` and `/private/tmp/board-gate-final-xNJOPx`. The first sandbox blocked `/bin/ps`, causing owner checks in the first focused attempt to fail (exit 101, 9 / 4 / 0). The corrected harness allowed that executable while preserving the home and outbound port restrictions.

`command -v fish` exited 0 and `id -u` exited 0 with UID 501. Missing `fish` and the previously reported root-only `n7_packaging` baseline failure are environment findings from earlier runs. The root-mode installer refusal is documented in `docs/archive/OVERNIGHT_REPORT_29.md`. This host has Fish and these runs were unprivileged.

## Intermittent stop failure

The PL-106 failpoint gate log identified `stop_is_a_noop_when_nothing_is_listening` in `crates/hboard/tests/w13_first_run.rs`. Its `stop` exited 1 with `could not probe …/v1/status …; refusing to signal`. The logged retry passed. The fixture obtains an ephemeral port by binding a socket and then drops it before spawning `stop`, so another process can take the port before the request. The historical error omits the underlying I/O cause. Port reuse remains a hypothesis, and this test does not launch a daemon.

The interrupted run's isolated shell loop passed runs 1–7 (91 tests) and stopped on run 8 (12 passed, 1 failed, exit 101). The failing test was `restart_uses_systemctl_when_supervised`. Its production `hboard up` command exited 1 after waiting 10 seconds, even though the daemon had bound an ephemeral port. The failure log showed the sweeper's JSON log text immediately followed by `listening on 127.0.0.1:<port>` on the same line, with the sweeper's newline arriving after the readiness message. In `crates/hboard/src/main.rs`, `up` combines daemon stdout and stderr into one file and `scan_new_listening` accepts only lines that start with `listening on `. This is a production readiness race. A test-only readiness wait would leave the failing CLI path in place. The owner needs to decide the production fix.

The fresh loop ran `cargo test -p hboard --test w13_first_run` 21 times. Runs 1–20 each exited 0 with 13 passing tests. Run 21 exited 101 with 12 passing and one failing, `restart_refuses_a_non_hboard_listener`. The real no-op stop test passed on all 21 runs. The failing restart reported the same generic probe error as the historical no-op stop failure, even though its stub retained the ephemeral listening socket and its TCP readiness check passed. The error does not establish a shared cause. Both loops stopped at their first failure, and neither reached 30 runs. The fresh failing output is retained as `stop-21.log` in the gate log directory.

## Real daemon and MCP shim

The probe staged a plain project without a domain configuration file and a catalog project with `examples/hboard/domains.yaml`, then ran `hboard daemon` under a temporary home. `GET /v1/status` returned HTTP 200 after readiness. `POST /v1/records` returned HTTP 200 for each project.

| Command and operation | Result |
| --- | --- |
| `hboard token create --role builder --machine holding --project catalog` | Exit 0 |
| `hboard mcp`, holding session, `join`, `claim_next`, `report_papercut` | Exit 0 and RPC success for each call |
| `hboard token create --role builder --machine idle --project catalog` | Exit 0 |
| `hboard mcp`, idle session, `join`, `report_papercut` | Exit 0 and RPC success for each call |
| `hboard daemon`, graceful shutdown | Exit 0 |

| Command | Exit | Stdout lines | Stderr |
| --- | ---: | ---: | --- |
| `hboard export evals --domain code --include-papercuts` | 0 | 2 | Empty |
| `hboard export evals --domain growth --include-papercuts` | 0 | 0 | `No evaluation examples for domain "growth".` |
| `hboard export evals --domain unknown-gate --include-papercuts` | 1 | 0 | `Error: "Unknown domain \"unknown-gate\": no configured project defines it."` |

Both rows were catalog papercuts and their record IDs matched the two MCP reports. All exports were checked for both temporary tokens, both session IDs, the `suggested_fix` field, and the submitted context text. None appeared.
