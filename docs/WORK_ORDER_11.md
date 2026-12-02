# HBoard work order 11 (Rust agent): make the tests independent of the owner's daemon, then push work order 10

Written go for W11-1 and W11-2. Save as `docs/WORK_ORDER_11.md`. Progress `docs/OVERNIGHT_PROGRESS_11.md`, report `docs/OVERNIGHT_REPORT_11.md`, tags `checkpoint/start-11`, `checkpoint/W11-<n>`, `checkpoint/end-11`. Rules of work orders 2 and 7 apply. You were right not to stop the owner's daemon: never touch a process you did not start.

The first W11-1 wording is withdrawn. It asked `hboard up` to print an `E-CFG-*` code and exit 1 before any probe. README lines 89-90 and `cli.rs` document exit 1 as "the daemon died at start, log tail printed" and exit 3 as "the resolved address answers but is not this daemon". That order contradicted the docs. `hboard up`, the README and `cli.rs` stay exactly as they are.

## W11-1 (revised, 20 min) Make the tests independent of the owner's daemon; no behaviour change

The only defect is that `up_exit_1_on_corrupt_daemon_yaml` resolves its address to the default `http://127.0.0.1:7878`, where the owner's real daemon listens, so it gets exit 3 on any machine that runs HBoard. The resolution order is `--url`, then `HBOARD_URL`, then `daemon.addr` if it answers, then `listen` from daemon.yaml, then 7878 (see `up.rs`). A corrupt yaml gives no `listen`, so the test falls to 7878. Fix the test, not the product: bind a throw-away `TcpListener` on `127.0.0.1:0`, read its port, drop it, and pass `--url http://127.0.0.1:<that port>` to `up` (or set `HBOARD_URL` on the child; the fixture removes it by default). Keep every assertion: exit 1, `E-CFG` in the log tail, no "listening on".

Then audit the workspace for the same dependency on a real daemon: `grep -rn "7878\|127.0.0.1:7878"` in `crates/*/tests`, tests that run `hboard` (`up`, `status`, `doctor`, `file`, `enroll`, `pair`, `token`) with a temp `HOME` but without `--url`, `HBOARD_URL` or a `listen` in a fixture daemon.yaml. Fix each in under 15 lines with the same pattern. List what you changed and anything you left.

To prove it: start a real daemon of your own on 127.0.0.1:7878 (never stop the owner's; if one is already there, use it), run `bash scripts/verify.sh`, and print the OK line. Say in the report which daemon was listening during the run.

## W11-2 (10 min) Gate, push, tags

With W11-1 done, run `bash scripts/verify.sh` and `bash scripts/e2e.sh`; both must print their OK line with the owner's daemon still running (say so in the report). Then push to `main` (rebase on `origin/main` first), create the missing tags `checkpoint/W10-1` to `checkpoint/W10-3`, `checkpoint/end-10`, `checkpoint/W11-1`, `checkpoint/W11-2`, `checkpoint/end-11`, commit `docs/OVERNIGHT_REPORT_10.md` and the progress notes. Report W10-3 honestly: the exact design (which cookie, its attributes, when it is deleted), how many lines, and the TCP test that proves the code is absent from every URL and that a replay returns 403.

## Report

`docs/OVERNIGHT_REPORT_11.md`: both items with commit, the command that proves each re-run on the pushed tree, the list of tests that depended on the ambient daemon and what you did about each.
