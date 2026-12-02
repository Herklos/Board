# Overnight report 9

Work started at `0277c16` (`checkpoint/start-9`). The baseline gate passed
684 tests. The claims below were replayed on the pushed Rust tree `f986b52`
with temporary fixtures.

| Item | Commit | Checkpoint | Result |
|---|---|---|---|
| W9-1 | `27a9f09` | `checkpoint/W9-1` | Chrome can submit the native pairing form. Daemon responses send an origin-only referrer. |
| W9-2 | `e857231` | `checkpoint/W9-2` | Reduced inbox serialization time, constrained legacy form widths, checked 1,000 idle sockets and isolated E2E temp-file accounting. |
| W9-3 | `f986b52` | `checkpoint/W9-3` | Archived completed order 7 material and closed finding F-002. F-001 remains open. See DN-36. |

## W9-1 native forms in Chrome

The red TCP test observed `no-referrer` on all four responses (`/pair`,
`/login`, `/legacy` and the 403 refusal). The code now sets
`Referrer-Policy: origin`, so a referrer carries the scheme, host and port
and omits the pairing path and query.

Real Chrome output from `bash app/scripts/e2e-ui.sh sessions` on `ui/Z`
with the tested Rust executable selected through `HBOARD_BIN`.

```text
Before (exit 1)
{"scenario":"native pairing form","status":403,"sentOrigin":"null","referrerPolicy":"no-referrer","errorCode":"foreign_origin"}
AssertionError: The daemon refused its own native pairing form

After (exit 0)
{"scenario":"native pairing form","status":303,"sentOrigin":"same origin","referrerPolicy":"origin"}
```

The Chrome runner reached the inbox after the 303. The TCP checks verify
that null and foreign origins, and a foreign Host, still return
`403 foreign_origin`. The Exact app's fetch-based requests and inbox passed
with the bundle's existing `no-referrer` policy. The tests used desktop Chrome
with mobile viewport settings. Physical phones remain unverified.

## W9-2 measurements and fixture cleanup

### Inbox latency

50 loopback requests per fixture, from request start through receipt of the
full response body, on macOS arm64 with a debug daemon. Both fixtures held
10,000 records, 100,000 events, 300 holds and 5,000 approvals with associated
steps and records. The fixtures differed in how many approvals were pending.

| Pending approvals | Before p50 | Before p95 | Pushed p50 | Pushed p95 |
|---:|---:|---:|---:|---:|
| 500 | 23.6 ms | 26.3 ms | 21.1 ms | 23.3 ms |
| 5,000 | 172.5 ms | 180.5 ms | 146.0 ms | 155.0 ms |

The 5,000-approval p95 stayed under 200 ms. The p50 remains above 100 ms.
The statement-count regression passed on the pushed tree. Statement count
stays flat, while the result and per-row serialization grow with the number
of approvals.

Temporary server timers isolated the phases at 5,000 pending. Each cell is
the median of 50 readings. The 18-line production diff for the inbox fix
hands the existing projections directly to the response serializer.

| Server phase | Before | After |
|---|---:|---:|
| Pending approval query and row decoding | 5.6 ms | 5.8 ms |
| Batched step and record lookups, including row decoding | 33.4 ms | 34.0 ms |
| Per-approval projection | 25.3 ms | 26.1 ms |
| Final JSON assembly and response serialization | 95.2 ms | 69.2 ms |
| Whole handler | 164.8 ms | 139.5 ms |

### Legacy width and idle sockets

The solo-day `/legacy` page measured 182 px at a 160 px viewport before the
fix. Chrome measured 160 px after the fix in both the solo-day and overnight
worlds. The page wraps long text, constrains controls to their form width,
and retains the 44 px touch targets.

The soft descriptor limit was already 1,048,575. The first unpaced full
gate reset connection 695 of 1,000 with `Connection reset by peer (os error
54)`. The host's `kern.ipc.somaxconn` was 128. The revised test opens sockets
in batches with fresh HTTP probes and checks that all 1,000 are still open.
It passed three focused runs and the full gate.

### Temporary entries

The old E2E runner counted 184,760 pre-existing `hboard-*` entries before
and after its W8 run. The new runner checks its isolated `TMPDIR` for entries
newer than its start marker. A deliberate 12-entry fixture leak failed the
new check and printed the first 10 names. The real E2E suite reported zero
new entries for each test file.

A separate default workspace integration-test audit measured each binary
in an isolated temporary directory. These were the three highest counts.

| Test file | Before | Follow-up |
|---|---:|---|
| `invariants.rs` | 400 | 0 after the per-project directory guard |
| `h3_shutdown.rs` | 48 | 0 after fixture cleanup follows child shutdown |
| `s1_app.rs` | 25 | Deferred. Both router fixtures and real-process fixtures, plus their separately created app directories, need ownership changes beyond 15 lines. |

## Claims check

The Rust commands were rerun with `HEAD` equal to `origin/main` at
`f986b52`. The browser commands were replayed from the original `ui/Z`
script revision `f6f134d` using an archived copy, the installed Exact
toolchain and the local bundle. `HBOARD_BIN` pointed at the pushed Rust
tree's debug executable.

```sh
cargo test -p hboard --test e2e_solo_day native_form_pages_keep_same_origin_and_reject_null_origin
cargo test -p hboard --test h8_web post_wrong_origin_refused
cargo test -p hboard --test w3_ui_fields w8_needs_you_statement_count_does_not_grow_with_approvals
HBOARD_E3_PENDING=500 cargo test -p hboard --test e2e_volume -- --ignored --nocapture
HBOARD_E3_PENDING=5000 cargo test -p hboard --test e2e_volume -- --ignored --nocapture
bash scripts/e2e.sh
cargo test -p hboard --test b1_readme
```

```sh
bash app/scripts/e2e-ui.sh sessions
bash app/scripts/e2e-ui.sh layout solo-day 160 legacy --assert-width
bash app/scripts/e2e-ui.sh layout overnight 160 legacy --assert-width
```

The full gate returned `VERIFY OK 686 tests (default 360 + failpoint 326)`.
The E2E replay and Chrome replay results are recorded below.

- E2E replay printed `E2E OK (temp entries newer than the marker 0 -> 0)`.
- Native pairing replay returned 303, sent the same origin and reached the
  inbox. Both legacy layout replays returned 200, with 160 px viewport and
  scroll width and no page errors.
- All four `b1_readme` checks passed. The order 7 progress file was already
  absent. The two remaining order 7 documents were removed, the work order 2
  instructions were retained, and `F-001` is the only finding in the register.
