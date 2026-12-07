# KNOWN GAPS — review findings, all open at start of fix plan

## OpenCode turn status and board leases

`ended done` reports that the adapter observed a turn finish, not that a
leased board step was released or accepted. The runner's queue view is an
aggregate count and does not expose the session's lease or submission
outcome locally. Confirm task completion on the board.

The [PL-94b trial](notes/PL-94b-opencode-real.md) observed both guards on
live OpenCode and a relaunched server retaining the existing lease
without prompt replay. Automatic continuation of interrupted work was
not shown. Usage can be reported late or omitted, so a turn can
overshoot the token budget; reported cost is not a spend limit. The live
duration abort was unconfirmed, so the runner closed the server.
Neither that fallback nor an abort response proves provider-side
termination.

OpenCode releases its reserved loopback port before the server binds it.
Another process can take it in that window (E-RUN-035; DN-369).

## T3 OAuth client lifecycle

Each runner run that pairs without `oauth_client_id_env` registers a client
that remains inert after session revocation. No supported deletion was
verified on the pinned build. Operators can supply an existing client by
environment variable (DN-289). Automatic persistence between runs is an
improvement to decide separately and is not implemented.

## Runner integration-test timing

`c8_projects.rs` still uses fixed observation windows for negative assertions:
idle work must not start, completed work must not restart, invalid durable state
must not start work, and a session waiting for human input must not restart.
These windows can miss a late transition on a slow host. Replacing them requires
a positive signal that the runner evaluated the relevant state. Existing bounded
polls elsewhere in the file also retain fixture-specific deadlines.

Other real-time dependencies include sleeps around uptime interval boundaries
in `wo37_daemon.rs` and a fixed delay before signaling shutdown in
`wo22_work_loop.rs`, which assumes the wait request has reached the daemon.

| # | Finding | Status | Closed by |
|---|---|---|---|
| 1 | Person-only approval boundary has no HTTP/shim-level test | closed | 1b72c57 |
| 2 | hboard grants hardcodes roles, ignores roles.yaml, stdout only | closed | 41703aa |
| 3 | No login page; UI secret set as cookie by hand | closed | 4ab844c |
| 4 | Shim hand-written; replies to notifications; exits on malformed input | closed | c1d436b |
| 5 | ~40 unwrap() in store and more elsewhere | closed | 70ef4b3 |
| 6 | 11+ section-19 test names missing | closed | 74013c7 |
| 7 | Skills not shipped | closed | 7cd2f6d |
| 8 | Schedules advance flat 24h, no cron parsing | closed | 5879cb5 |
| 9 | Web UI HTML lives in crates/hboard/src/api/server.rs | closed | a7761df |
| 10 | Root README one line; no harness wiring docs | closed | 08596e0 |
| 11 | M5/M6 built beyond scope; report lacked Decisions/Deviations | open (logged) | 53c678a |
| 12 | Pushed to main, prompt said master | open (logged) | 53c678a |

## Phase C additions (prompt 3)

| # | Finding | Status | Closed by |
|---|---|---|---|
| K8-land | Landing proof on the exact trunk tree and conflict reopening | closed (N5) | c02b3fc |

| KC0 | verify wrote before validating; claim offered blocked steps (B1/B2) | closed | c3d4272 |
| KC1 | no schema migrations | closed | 002e2b4 |
| KC2 | multi-write moves not atomic | closed | 2640342 |
| KC3 | daemon did not load the project's .hboard/ | closed | 7761085 |
| KC4 | runs not pinned to the workflow snapshot; schedules advanced flat 24h | closed | 225a7d3 |
| KC5 | guards/loops/independence not per design (D4-D7) | closed | f846323 |
| KC6 | validator lacked the rules the engine relies on | closed | 2f617ec |
| KC7 | gate/file/land entries did not execute | closed | 499377c |
| KC8 | one daemon hosted only the first project | closed | 9d8c77f |
| KC9 | needs-you did not show holds/gate approvals/needs_check/waiting spec | closed | a0fcb7e |
| KC10 | no real-process test; listen could not take port 0 | closed | this commit (C10) |
| KC11 | no way to file an item outside tests (no API endpoint, no UI form, no CLI) | closed | this commit (C11) |
| KC12 | hostile free text is stored in the DN-2 form and changes nothing. Sanitized fields (title, criterion, evidence, approval summary, verify note, fact text, learning text) round-trip as `sanitize_text`. Cited spec ids, the source note, `failing_clause` and `reason_code` stay byte for byte. The owner file route still splits `cited` on commas. The corpus covers injection, tool JSON, YAML, HTML, SQL, paths, controls, NUL, CR/LF, bidi, zero-width, emoji, ANSI and DEL, at the engine and on `POST /v1/records` plus `/v1/call`. Over-limit input is `too_large` with no partial write. Backup, restore and export keep the stored bytes. No sample sets a hold, decides an approval, or adds an extra event (DN-52). | closed | this commit (KC12) |
| N4-starvation | a holder could release a capacity-1 resource and claim a newer step by record id while an older queued step waited. Acquiring a step now refuses with `resource_busy` and writes no lease when an older queued step, or an older verifying step that does not already hold a lease, still has that resource reserved. A waiter with a session of its role and team stays reserved. A waiter with no such session stays reserved until the record `created_at` plus that resource's `lease_minutes`. Age is `steps.rowid`. No new table (DN-92). | closed | this commit (N4-starvation) |
| F-001 | a request carrying about 100 cookies was closed with no status line (P3; end-to-end round, work order 7). Cause: hyper HTTP/1 `half_close` defaults to false, so a client that shuts its write half after a complete request never receives the response; `max_headers` 100 separately yields an empty 431 once header fields exceed 100. The daemon now sets half-close, raises the parser cap to 1024, and answers 431 `headers_too_large` (JSON, `Connection: close`) before any handler when a request has more than 100 header fields or 64 cookie pairs (DN-42). | closed | this commit (F-001) |
| needs-you-latency | `GET /v1/needs-you` at 5,000 pending approvals missed the debug p95 budget of 200 ms (p50 180.9 ms, p95 211.4 ms). The handler re-parsed each `created_at` on every comparison, built each approval as a JSON value, and serialized the array with serde. It now parses each `created_at` once and writes the approval bytes directly. The JSON and the DN-37 order are unchanged (DN-91). | closed | this commit (needs-you) |
