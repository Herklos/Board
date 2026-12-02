# Overnight report 11

Work started at `99aaf96` (`checkpoint/start-11`). The withdrawn W11-1 wording
would have changed `hboard up`. README lines 89-90 and `cli.rs` document
exit 1 as the daemon dying at start, with a log tail, and exit 3 as the
resolved address answering but not being this daemon. `hboard up`, the
README and `cli.rs` are unchanged.

| Item | Commit | Checkpoint | Result |
|---|---|---|---|
| W11-1 | `bc0e70d` | `checkpoint/W11-1` | `up_exit_1_on_corrupt_daemon_yaml` no longer falls through to 127.0.0.1:7878. |
| W11-2 | this commit | `checkpoint/W11-2` and `checkpoint/end-11` | Gate, e2e, reports, and the push of work orders 10 and 11. |

`checkpoint/end-10` is this same commit, because the work order 10 report
lands here too.

## Daemon during the runs

Pid 1304, `/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2 12:27:22
2026, was the only listener on 127.0.0.1:7878 at the start and end of
`bash scripts/verify.sh` and `bash scripts/e2e.sh`. It was not stopped.
No second daemon was started. `HBOARD_URL` was unset in the shell that
launched both.

```text
VERIFY OK 694 tests (default 364 + failpoint 330)
E2E OK (temp entries newer than the marker 0 -> 0)
```

## W11-1

`up` does not accept `--url`. `Commands::Up` has `foreground` and `json`
only, and `cmd_up` calls `resolve_url(None)`. The order allows `HBOARD_URL`.
`Fixture::command` removes that variable, so the test sets it afterwards.

The test binds a `TcpListener` on `127.0.0.1:0`, reads the port, drops the
listener, and sets `HBOARD_URL` to `http://127.0.0.1:<port>`. The probe is
connection refused, the child daemon dies on the corrupt file, and `up`
returns 1. The assertions are unchanged: exit 1, `E-CFG` in the log tail,
no "listening on". `git diff --stat 99aaf96 bc0e70d` is 13 insertions and
1 deletion in `crates/hboard/tests/s2_up.rs`.

Replay on the pushed tree:

```sh
cargo test -p hboard --test s2_up up_exit_1_on_corrupt_daemon_yaml -- --exact
```

That test passed on `bc0e70d` while pid 1304 was listening.

## What the audit changed, and what it left

Changed: `up_exit_1_on_corrupt_daemon_yaml` only.

Left. Each of these already has a parsed `listen`, an explicit URL, or does
not call `resolve_url`.

- Other `up` calls in `crates/hboard/tests/s2_up.rs` use `listen: 127.0.0.1:0`, `0.0.0.0:0`, or an address the test itself binds (`up_exit_3_on_foreign_listener`). `init_from_installed_binary_in_empty_dir` runs `init` and `validate`.
- `e7_ten_concurrent_up_exactly_one_daemon` in `crates/hboard/tests/e2e_faults.rs` runs `up --json` with `listen: 127.0.0.1:0`. It does not strip `HBOARD_URL`. The variable was unset for this run.
- `e8_cli_misuse_exit_codes_no_daemon` in `crates/hboard/tests/e2e_shim_cli.rs` sets `HBOARD_URL` to `http://127.0.0.1:1` and writes `listen: 127.0.0.1:0`.
- `enroll_without_daemon_exits_2` in `crates/hboard/tests/s3_enroll.rs` writes `listen: 127.0.0.1:0`. Other enroll and token calls in that file set `HBOARD_URL` to the spawned base.
- `doctor_binary_json_and_bad_yaml_exit_2` in `crates/hboard/tests/h7_doctor.rs` overwrites daemon.yaml with `nope: [` and runs `doctor`. Doctor does not call `resolve_url`. Other doctor homes use `listen: 127.0.0.1:0`.
- `crates/hboard/tests/s1_app.rs` runs `doctor` and `status --url`. The daemon file has a listen.
- `crates/hboard/tests/e2e_config_fuzz.rs` writes `listen: 127.0.0.1:0`. The mutations run `validate`. Later `doctor` runs after the workflow file is restored.
- `crates/hboard/tests/daemon_process.rs`, `b8_tokens.rs`, `h1_crash.rs`, `b4_ui_journey.rs`, `e2e_solo_day.rs`, `e2e_concurrency.rs`, `e2e_time_shutdown.rs` use a temp HOME and `listen: 127.0.0.1:0`. `file` calls pass `--url`. `token` uses the direct database when port 0 does not answer.
- `crates/hboard/tests/e2e_auth_matrix.rs` uses `listen: 0.0.0.0:0` with `public_url`.
- `crates/hboard/tests/c3_config.rs` writes `listen: 127.0.0.1:7878` for `daemon --check`, which returns before it binds.
- `crates/hboard-mcp/tests/autostart.rs` writes that listen string and calls `autostart_allowed`. No process is spawned.
- `crates/hboard-core/tests/config_errors.rs` loads config in process. The `7878` strings there, and in `s2_up.rs` `resolve_url_order` / `display_url` / `local_probe_url`, `s4_peer.rs` `check_listen`, and `w4_wildcard.rs` `public_url`, are literals.
- `scripts/verify.sh` starts its own daemon on port 0, sets `HBOARD_URL` to that address, then unsets it. `scripts/demo.sh` mentions 7878 and is not the gate.

## W11-2

Both OK lines are above. Replay of the work order 10 tests on `bc0e70d`,
still with pid 1304 listening:

```sh
cargo test -p hboard --test m3 --test c9_web reopen_and_withdraw
cargo test -p hboard --test w10_inbox aged_approvals_lead_needs_you_and_ties_break_by_id
cargo test -p hboard --test s5_pair pairing_link_drops_the_code_from_later_urls
cargo test -p hboard --test h5_logging logs_never_contain_secrets
cargo test -p hboard --test e2e_solo_day native_form_pages_keep_same_origin_and_reject_null_origin
```

Each of those printed ok. `bash scripts/verify.sh` and `bash scripts/e2e.sh`
are the gate replays.

## W10-3, as built

DN-39. Production change in `crates/hboard/src/api/server.rs` from `38d6a9b`
to `99aaf96`: `git diff --numstat` is 53 insertions and 7 deletions.

A live `GET /pair?code=` returns 303 with `Location: /pair` only after
`pair_code_label` returns `Ok(Some(_))` and the code came from the query.
The `Set-Cookie` value is the raw code, not the hash:

`hboard_pair=<code>; HttpOnly; SameSite=Strict; Path=/pair; Max-Age=300`

plus `; Secure` when `state.secure_cookie()` is true (`public_url` starts
with `https://`). Invalid, used, or expired codes stay 403, with no
redirect and no cookie. An empty code and no cookie stays 400, "Missing
pairing code." The HTML confirmation arm is the original format string,
with the code in a hidden field. No script was added.

Every `POST /pair` goes through `finish_pair`, which appends (it does not
replace) a clearing cookie:

`hboard_pair=; HttpOnly; SameSite=Strict; Path=/pair; Max-Age=0`

plus `; Secure` when the UI cookie is secure. The TCP test is
`pairing_link_drops_the_code_from_later_urls` in `crates/hboard/tests/s5_pair.rs`.
It follows the 303, checks later URLs have no code, and a replay of the
original link returns 403.
