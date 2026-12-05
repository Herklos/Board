# Overnight verification 41

Verified `63c4a430dfe45d69bdaa51422775f5ce02ffaf2e` on `gate-63c4a43`. The remote `main` still pointed to that commit at handoff recovery. No Rust, fixture, configuration, or permission changes.

## Owner decision: production readiness race

The original `stop_is_a_noop_when_nothing_is_listening` failure did **not** recur. The broader stop/restart file did fail: seven consecutive runs passed, then `restart_uses_systemctl_when_supervised` failed on run 8 (12 passed, 1 failed). The loop stopped at the first failure as requested.

The failure occurred during the test's initial `hboard up`, before the supervisor restart. Production `spawn_daemon` sends both child streams to the same append log; the sweeper JSON and the readiness announcement landed on one line: `…}listening on 127.0.0.1:55819`. `scan_new_listening` in `crates/hboard/src/main.rs` only recognizes a line beginning with `listening on `. It missed the already-listening daemon, timed out after ten seconds, and killed it. This was an ephemeral port; neither a longer timeout nor a test-side readiness wait would recover the missing prefix. This is a production startup defect, not evidence that the earlier no-op stop failure had the same cause. Stop here for the owner to decide how to fix readiness; no test-only workaround was applied.

## Gate evidence

| Command | Exit | Test results (passed / failed / ignored) |
|---|---:|---|
| `cargo fmt --all -- --check` | 0 | — |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | — |
| `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` | 0 | — |
| `cargo test --workspace`, initial attempt | interrupted (143) | 348 / 0 / 2 from completed targets |
| `cargo test --workspace`, first isolated attempt | terminated; Cargo exit not recorded | 120 / 0 / 0 from completed targets |
| `cargo test --workspace`, corrected isolated run | 101 | 347 / 1 / 2 before Cargo stopped |
| `cargo test -p hboard --features failpoints` | interrupted; exit not recorded | 37 / 0 / 0 from completed targets |
| `bash scripts/verify.sh` | not reached | — |
| `cargo test -p hboard --test w13_first_run`, initial sandbox | 101 | 9 / 4 / 0 |
| Same command in corrected sandbox, runs 1–7 | 0 each | 13 / 0 / 0 each |
| Same command, run 8 | 101 | 12 / 1 / 0 |
| `cargo test -p hboard --test b1_readme` (last test command) | 0 | 4 / 0 / 0 |

The first sandbox rejected `/bin/ps`, breaking process-owner checks in four tests. Allowing that executable in the test harness removed those failures while retaining the temporary home and the outbound port 7878 restriction. The corrected workspace command stopped at `n7_packaging::launchd_restarts_the_daemon_it_started` (`launchctl bootstrap` error 5); the other 19 packaging cases passed. Root-mode `n7_packaging` failures are a previously documented baseline limitation (installer refuses root); missing `fish` is another historical environment failure. Neither condition applied here (UID 501, `fish` available). Raw command logs, including the first failed loop iteration, are in `/private/tmp/board-gate-logs`.

## Real daemon

`python3 /private/tmp/board-gate-logs/smoke.py` exited 0. `hboard daemon` bound port 0 on loopback with a temporary home; `/v1/status` returned HTTP 200. The two `POST /v1/records?project=…` calls returned 200, one in the project without `domains.yaml` and one in the project using `examples/hboard/domains.yaml`. Two `hboard token create --role builder --machine … --project catalog` calls exited 0. Through `hboard mcp`, both `join` and `report_papercut` calls succeeded for each session (CLI exit 0); the holding session's `claim_next` also succeeded. The daemon shut down with exit 0.

| Command | Exit | stdout lines | stderr |
|---|---:|---:|---|
| `hboard export evals --domain code --include-papercuts` | 0 | 2 | empty |
| `hboard export evals --domain growth --include-papercuts` | 0 | 0 | `No evaluation examples for domain "growth".` |
| `hboard export evals --domain unknown-gate --include-papercuts` | 1 | 0 | `Error: "Unknown domain \"unknown-gate\": no configured project defines it."` |

Both `code` rows were the filed papercuts. Export output was checked for the minted tokens, joined session IDs, submitted context and suggested-fix text, and the corresponding keys; none appeared.
