# Overnight report 5

Work order 5 began at `250a007`. The UI agent advanced `origin/main` to
`49a4011` during the work. The five W5 commits were rebased onto that revision
before publishing. The work order changed only `app/README.md` under `app/`.

## Checkpoints

| Item | Commit | Tag | Result |
|---|---|---|---|
| W5-1 | `4effd06` | `checkpoint/W5-1` | Both READMEs describe building and embedding the pinned UI. B1 checks the app README's relative links and backticked paths. |
| W5-2 | `f17beaa` | `checkpoint/W5-2` | Doctor and status report the embedded source and warn with build steps for a placeholder binary. Status also shows the active source, including the directory override. |
| W5-3 | `46e77d6` | `checkpoint/W5-3` | The HTTP regression test counts SQL statements before and after 3,000 unrelated events and asserts zero event statements in both runs. The tests also cover omitted projection fields. |
| W5-4 | `de3ba0e` | `checkpoint/W5-4` | SQLite writes to a staging file created at mode 0600. The completed copy is published atomically under its per-version backup name. The creation-mode test passed with umask 000. |
| W5-5 | `ffac0a6` | `checkpoint/W5-5` | The peer-gated root sends visitors to the real app with a query-preserving 303 and no-store. The protected server-rendered board is at `/legacy`, and the placeholder root still serves that board. |

## Coverage for tests removed by 9b793cc

| Removed test | Current protection |
|---|---|
| `g2_created_at_is_bounded_not_event_scanning` | `needs_you_does_no_event_queries_with_3000_unrelated_events` asserts equal responses and equal, nonzero statement counts against real SQLite before and after inserting 3,000 unrelated project events. `g2_approval_created_at_stored_on_row_absent_for_older_rows` checks the exact stored time and omission for legacy rows. |
| `needs_you_handler_does_not_scan_events` | The same HTTP regression test asserts that zero executed SQL statements touch the events table, at both fixture sizes. |
| `slim_projections_omit_fields_when_unavailable` | `g3_record_hold_expands_record_team_and_ghost_holds_do_not` checks the exact slim record for empty fields and absent workflow. `slim_record_omits_title_for_malformed_fields` covers invalid JSON. `g1_approval_expands_step_and_record_missing_association_absent` checks the exact five-key step object. |

## Deviations

- `b4_ui_journey` requests `/legacy` for the server-rendered journey and login checks.
- `c9_web` requests `/legacy` for the holds and approvals dashboard.
- `c11_web` requests `/legacy` and expects the New item form to return there with the project query.
- `h8_web` checks the dashboard headers and escaped markup at `/legacy`.
- `f1_login` checks the legacy page's authentication and CSP at `/legacy`.
- `s1_app` checks the legacy headers at `/legacy` and adds real-process root tests for both bundle cases.
- `c12_forms` expects hold and approval forms to return to `/legacy` with the project query.
- `s4_peer` checks both dashboard entry points in the owner route table.
- `h7_doctor` expects exit 1 for an otherwise healthy placeholder binary and exit 0 for an otherwise healthy dist binary, matching the existing doctor warning rule.
- The directory override changes the served source to `dir`. Doctor and status still warn if the compiled-in bundle is the placeholder.

## X2 clean-clone audit

X2 is recorded by `checkpoint/X2`. Four independent GitHub clones started
from `checkpoint/W5-5` (`ffac0a6`), each with an empty build target. The
first three ran `bash app/scripts/setup.sh` and `bash app/scripts/build.sh`
using Exact pin `ee29a95e6de578726b076038159089f1957ff538`. All four ran
`cargo build --release` and started their release daemon on a loopback port
with a temporary HOME. The fourth skipped UI setup and build.

| Clone | GET /v1/status app.source and hash | GET /app/ | GET / | Doctor |
|---|---|---|---|---|
| 1 | `dist`, `6d2995574013e7c4` | 200, generated HTML and JS matched | 303 to `/app/`, query preserved, no-store | Embedded dist, exit 0 |
| 2 | `dist`, `6d2995574013e7c4` | 200, generated HTML and JS matched | 303 to `/app/`, query preserved, no-store | Embedded dist, exit 0 |
| 3 | `dist`, `6d2995574013e7c4` | 200, generated HTML and JS matched | 303 to `/app/`, query preserved, no-store | Embedded dist, exit 0 |
| 4 | `placeholder`, `288bfc1c92e6f096` | 200, committed placeholder HTML matched | 303 to `/login` without the cookie, 200 legacy dashboard with it | Placeholder warning with UI build and binary rebuild steps, exit 1 |

All three generated index responses had SHA-256
`ac983c3b665ca11d7ae77555de90d1f34b0647deb74fe0d768a8760cd1271785`.
Clone 1 passed 41 release tests across `s1_app`, `s4_peer` and `h7_doctor`
with the actual dist bundle embedded. The temp HOME and release process were
cleaned up after each run.

## Verification

The verification gate on the five W5 commits before publishing returned
`VERIFY OK 650 tests (default 341 + failpoint 309)`.
