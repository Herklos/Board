# Work order 11 progress

Base `99aaf9651103bdb3e19ceb1865e4f680daff576e` (`checkpoint/start-11`).
Start UTC 2026-12-02T13:03:02Z.

The first W11-1 wording asked `hboard up` to exit 1 before any probe. The README and `cli.rs` document exit 1 as "the daemon died at start (a log tail is printed)" and exit 3 as "the resolved address answers but is not this daemon". That wording was withdrawn. No product change.

W11-1 (`bc0e70d`) changes `up_exit_1_on_corrupt_daemon_yaml` only. `up` has no `--url` flag. The test binds 127.0.0.1:0, drops the listener, and sets `HBOARD_URL`. Assertions stay exit 1, `E-CFG`, and no listening line. +13 −1.

Audit: no other test in `crates/*/tests` calls `up`, `status`, `doctor`, `file`, `enroll`, `pair`, or `token` with a temp HOME and without `--url`, `HBOARD_URL`, or a parsed `listen`. Left as they were. The list is in `docs/OVERNIGHT_REPORT_11.md`.

`bash scripts/verify.sh` printed `VERIFY OK 694 tests (default 364 + failpoint 330)`. `bash scripts/e2e.sh` printed `E2E OK (temp entries newer than the marker 0 -> 0)`. Pid 1304 (`/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2 12:27:22 2026) was the only listener on 127.0.0.1:7878 for both runs.
