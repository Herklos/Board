# Overnight report 10

Work started at `61be492` (`checkpoint/start-10`). The owner had reported
`VERIFY OK 686` on that commit. This session did not re-run the gate on
that commit. `origin/main` was still `61be492` at the fetch before this
report commit.

| Item | Commit | Checkpoint | Result |
|---|---|---|---|
| W10-1 | `ca8b0f8` | `checkpoint/W10-1` | Reopen and withdraw clear the record hold in the same transaction and write the release event. |
| W10-2 | `38d6a9b` | `checkpoint/W10-2` | `GET /v1/needs-you` lists aged approvals first. DN-37. |
| W10-3 | `99aaf96` | `checkpoint/W10-3` | A live pairing link answers 303 to `/pair` and carries the code in `hboard_pair`. DN-39. |

`checkpoint/end-10` is the commit that adds this report. That commit also
adds the work order 11 report, so `checkpoint/W11-2` and `checkpoint/end-11`
point at the same commit. `checkpoint/start-11` is `99aaf96`.
`checkpoint/W11-1` is `bc0e70d`, the test-only fix that lets the gate pass
while a daemon listens on 127.0.0.1:7878.

## Gate

`bash scripts/verify.sh` on `99aaf96` stopped in `cargo test --workspace`.
`up_exit_1_on_corrupt_daemon_yaml` (`crates/hboard/tests/s2_up.rs`) expected
exit 1 and got exit 3. `lsof` showed `hboard` pid 1304 listening on
`127.0.0.1:7878` (`/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2
12:27:22 2026 local). A corrupt daemon.yaml makes `hboard up` probe the
default URL before it can report the config error. That probe answered, and
the secret did not match, so `cmd_up` returned 3. The same listener was still
pid 1304 when this report was written. That process was left running.

`git diff --name-only 61be492 99aaf96` on `crates/hboard/tests/s2_up.rs`, `crates/hboard/src/main.rs` and `scripts/verify.sh`
is empty. Work order 10 did not change the test or the probe. Workspace
Clippy, the failpoint Clippy, and the rest of `scripts/verify.sh` did not run
on `99aaf96`, because the script stops at the first failure.

W11-1 (`bc0e70d`) changes only `crates/hboard/tests/s2_up.rs` (+13 −1). `up`
has no `--url` flag, so the test binds `127.0.0.1:0`, drops the listener, and
sets `HBOARD_URL`. With pid 1304 still the only listener on
`127.0.0.1:7878`, `bash scripts/verify.sh` printed:

```text
VERIFY OK 694 tests (default 364 + failpoint 330)
```

`bash scripts/e2e.sh` printed:

```text
E2E OK (temp entries newer than the marker 0 -> 0)
```

The listener at both the start and the end of each run was pid 1304,
`/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2 12:27:22 2026.
That process was not stopped. No second daemon was started. Report 9 records
`VERIFY OK 686 tests (default 360 + failpoint 326)` on `61be492`. This
session did not re-run that commit. The new total is 364 and 330. The
difference is four hboard tests, each counted in both passes:
`reopen_and_withdraw_clear_holds`,
`reopen_and_withdraw_drop_the_hold_and_replay`,
`aged_approvals_lead_needs_you_and_ties_break_by_id`, and
`pairing_link_drops_the_code_from_later_urls`. W11-1 adds no test.

## W10-1 holds

`close_hold` removes the record hold and appends the same closing event
release already writes (`kind` `release`, result `{"target","held":false}`).
The event's idempotency key is null (DN-38). Reopen calls it after the record
update. Withdraw calls it after successor holds are placed. Successor holds
stay. Invariant I11 says a withdrawn record has no open hold on itself.

Local re-run on `99aaf96`, filter `reopen_and_withdraw`:

```text
test reopen_and_withdraw_drop_the_hold_and_replay ... ok
test reopen_and_withdraw_clear_holds ... ok
test reopen_and_withdraw ... ok
```

## W10-2 approval order

DN-37. Only the `approvals` array of `GET /v1/needs-you` changes order. Rows
older than `approval_reminder_hours` (default 24, daemon clock) come first,
oldest first. The rest follow, newest first. An equal timestamp breaks the
tie by id, ascending. Holds stay in store order. No field was added or removed.

The fixture clock is epoch `1_700_000_000`. The reminder cutoff is
`1_699_913_600`. Before this order the route followed `ORDER BY id ASC`,
which for this fixture is:

`a, b, c, d, e, n00, n01, n02, n03, n04, n05, n06, n07, n08, n09, n10, n11, n12, n13, n14, n15, n16, n17, n18, n19`

After, asserted by `aged_approvals_lead_needs_you_and_ties_break_by_id`:

`b, c, d, a, e, n00, n01, n02, n03, n04, n05, n06, n07, n08, n09, n10, n11, n12, n13, n14, n15, n16, n17, n18, n19`

Aged epochs: `b` and `c` share `1_699_000_001` (tie by id), then `d`, `a`,
`e`. Fresh rows are newest first, with `n00` before `n01` at the same epoch.

Local re-run: `test aged_approvals_lead_needs_you_and_ties_break_by_id ... ok`.

## W10-3 pairing history

DN-39. `GET /pair?code=` answers 303 to `/pair` when the code is still valid,
and sets `hboard_pair` (`HttpOnly`, `SameSite=Strict`, `Path=/pair`,
`Max-Age=300`, `Secure` when the UI cookie is). The confirmation form keeps
the code in a hidden field. Every `POST /pair` answer deletes the cookie. An
invalid, used or expired code stays on the original URL and sets no cookie.
No script was added.

`git diff --numstat 38d6a9b 99aaf96 -- crates/hboard/src/api/server.rs` is
`53` insertions and `7` deletions. That is the production change for this
item. It is not over 60 lines.

Local re-run:

```text
test pairing_link_drops_the_code_from_later_urls ... ok
test logs_never_contain_secrets ... ok
test native_form_pages_keep_same_origin_and_reject_null_origin ... ok
```

Replay on `bc0e70d` (pid 1304 still listening). The same commands apply to
the pushed tree, which is this commit's parent plus the doc commit that
adds this file:

```sh
cargo test -p hboard --test m3 --test c9_web reopen_and_withdraw
cargo test -p hboard --test w10_inbox aged_approvals_lead_needs_you_and_ties_break_by_id
cargo test -p hboard --test s5_pair pairing_link_drops_the_code_from_later_urls
cargo test -p hboard --test h5_logging logs_never_contain_secrets
cargo test -p hboard --test e2e_solo_day native_form_pages_keep_same_origin_and_reject_null_origin
```

## UI scripts on `ui/Z`

Bun 1.4.2 was `~/.bun-1.4.2/bin/bun` (the default `bun` on `PATH` is 1.4.4).
`CHROME` was unset, so exact-env.sh used
`/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`. `HBOARD_BIN`
was this repo's `target/debug/hboard`. The `ui/Z` worktree was already dirty
and was not edited. `git status --short` there listed the same twelve paths
after the scripts as before them.

`bash app/scripts/e2e-ui.sh aged` exited 0:

```text
{"world":"overnight","records":60,"approvals":25,"holds":3,"needsCheck":3,"projects":["default"]}
{"scenario":"five aged approvals","aged":5,"ranks":[1,2,3,4,5],"wording":["1 d ago","1 d ago","1 d ago","1 d ago","1 d ago"],"shortSideAtLeast44":true,"withinHorizontalViewport":true}
{"scenario":"note editor","approveWhileTyping":false,"rejectWhileTyping":false,"confirmationWhileTyping":true}
```

`bash app/scripts/e2e-ui.sh decisions` exited 0:

```text
{"world":"overnight","records":60,"approvals":25,"holds":3,"needsCheck":3,"projects":["default"]}
{"scenario":"paired race","verb":"Approve","status":[409,200],"decisions":1}
{"scenario":"paired race","verb":"Reject","status":[200,409],"decisions":1}
{"scenario":"reload and repeated activation","sends":1}
{"scenario":"Unicode rejection at the text limit","bytes":16384}
{"scenario":"stale hash","status":409,"stillPending":true}
{"scenario":"live summary replacement","status":409,"staleSends":1,"newTextVisible":true}
{"scenario":"keyboard Enter repeat","keyboardSends":1}
{"scenario":"hold race","action":"release","statuses":[200,200],"changes":1,"remainsHeld":false,"recordStatus":"open"}
{"scenario":"hold race","action":"reopen","statuses":[200,200],"changes":1,"remainsHeld":false,"recordStatus":"open"}
{"scenario":"hold race","action":"withdraw","statuses":[200,200],"changes":1,"remainsHeld":false,"recordStatus":"withdrawn"}
```

`bash app/scripts/e2e-ui.sh lifecycle` exited 1. Pairing reached the inbox,
the address had no `code` query, and a replay of the original link returned
403. Back then failed `check-session-lifecycle.ts:50`: the page text did not
include `This pairing code`. That phrase is the spent-code page. The script
did not print `hasSpentCodeInHistory`, because the assertion is before that
log line. The `ui/Z` script was left as it was.

## After the gate

The `99aaf96` failure stays in the record above. The product was not changed
to chase it. The test fix is `bc0e70d`. This report is committed after
`VERIFY OK 694 tests (default 364 + failpoint 330)` and
`E2E OK (temp entries newer than the marker 0 -> 0)`, both with pid 1304
still listening. The push to `origin/main` follows this commit.

## Claims check

- W10-1 files and DN-38: `git show --stat ca8b0f8` (6 files, +197 −4, includes `docs/DECISIONS.md`).
- I11 text: opened `crates/hboard-core/src/testing.rs` and `crates/hboard/tests/invariants.rs`.
- W10-2 files, README needs-you sentence, DN-37: `git show --stat 38d6a9b` and opened `README.md` lines 217-219 and `docs/DECISIONS.md`.
- Before and after id order: opened `crates/hboard/tests/w10_inbox.rs` lines 6-10 and 126-130. The test passed on this re-run.
- W10-3 files, README pairing sentences, DN-39, S5 cell: `git show --stat 99aaf96` and opened `README.md` lines 208-210 and `docs/CONFORMANCE.md`.
- Pairing production size 53 insertions and 7 deletions: `git diff --numstat 38d6a9b 99aaf96 -- crates/hboard/src/api/server.rs`.
- No script in the confirmation page: opened the HTML arm of `pair_page` in `crates/hboard/src/api/server.rs`.
- `crates/hboard/tests/s2_up.rs`, `crates/hboard/src/main.rs` and `scripts/verify.sh` have no diff from `61be492` to `99aaf96`. From `99aaf96` to `bc0e70d`, `git diff --stat` on the test file is 13 insertions and 1 deletion.
- Before this push, `origin/main` was `61be492`. `git ls-remote --tags origin 'refs/tags/checkpoint/*10*'` listed `checkpoint/E10` and `checkpoint/H10` only. `checkpoint/start-10` existed locally and was not on the remote.
- UI outputs: this session's run of the three e2e-ui.sh commands, quoted above. `git -C /Users/user/Documents/dev/Perso/Board-ui status --short` was unchanged by that run.
- The owner's `VERIFY OK 686` was not produced by a command in this session.
