# HBoard: work order 2, fixes then S1 to S5

2026-12-01

This order sends the build agent through two fixes from the last review and then five steps, S1 to S5, that remove HBoard's first-run friction and make the daemon safe to reach from a phone. It touches neither Exact, nor a phone app, nor notifications. The agent needs only this document: every spec it needs is in section 5.

## 1 Mission and locked decisions

Starting state: `origin/main` at `a657ecd`, which fixes the two defects found in the review of `f415694` (stale README claims, wall-clock assertion) and reports `VERIFY OK 478 tests (default 248 + failpoint 230)`. The reviewer re-ran the gate on a 2-core machine and it did **not** pass: `h3_shutdown` failed in 4 of 6 isolated runs, for the reasons given under F3 in section 5. So the first real item of this order is F3, which makes the gate trustworthy before anything is built on it. The agent saves this order as `docs/WORK_ORDER_2.md`, verbatim. Work order 1 and prompt 3 stay in the repository and still apply to everything this order does not mention; where they disagree with this order on sequence, authorisation or rules, this order wins for these items.

The owner answered the six open decisions on 2026-12-01. Two refinements by the reviewer follow from them and are marked.

| # | Decision | Answer |
| --- | --- | --- |
| 1 | Where the app lives at runtime | Embedded in the binary; a folder override (`HBOARD_APP_DIR`) for development |
| 2 | Daemon on demand | Yes, opt-in with `HBOARD_AUTOSTART=1`, loopback URL only |
| 3 | Per-device sessions | Yes, built before the daemon may listen beyond loopback |
| 4 | Order | S1 to S5 first; the Exact spike S6 is not part of this order |
| 5 | Notification channel | ntfy first, later; not in this order |
| 6 | QR code for pairing | Use `qrencode` when it is on the PATH, print the link otherwise; no crate |
| R1 | Refinement: until the Exact spike, the embedded bundle is served under `/app/`, and `/` keeps serving today's pages | Keeps every existing UI test and the README valid; `/` moves to the app only in a later order |
| R2 | Refinement: device sessions live in their own file, `devices.db` next to `ui-secret`, not in a project database | Sessions are not project data; backup, restore and export of a project must not carry them |

## Authorisation

| Item | Status | Note |
| --- | --- | --- |
| Q1 setup, F3 | go | F3 fixes a flaky gate test and a signal-handler race found in review |
| S1, S2, S3, S4, S5 | go | this is the written "go" for these steps only |
| X1 clean-clone audit | go | replaces the R1 that was skipped last night |
| S6 to S10 (Exact spike, web manifest, ntfy, service install, native shell) | locked | do not start, do not design |
| N3, B9, N10, N5, N12, B10, N8, N11, R1 to R4 | not authorised here | stay skipped; X1 covers the clean-clone part of R1 |
| N6, N7, N9, N13 | locked | as in work order 1 |
| Licence, releases, publishing, GitHub settings or CI | not authorised | owner decisions |
| New dependencies of any kind | not authorised | see section 7 |

## 2 Operating rules for an unattended run

Nobody will answer questions. When this order is silent, take the smaller and more reversible option, record it as a numbered decision in the progress file, and carry on. Decision numbers continue from last night: the first new one is DN-11. Decisions D1 to D10 of prompt 3 and R1 and R2 above are never reopened.

### Setup (item Q1)

1. `git pull --ff-only`. Confirm HEAD is the commit named in section 1 or a descendant and the tree is clean. Record `git rev-parse HEAD`.
2. Save this order as `docs/WORK_ORDER_2.md`, verbatim. Create `docs/OVERNIGHT_PROGRESS_2.md` with the start time (`date -u +%FT%TZ`), the target end (start plus 10 hours) and the baseline numbers: test total from `bash scripts/verify.sh`, warning count, fmt and clippy state. Baseline numbers are written once and never edited.
3. Run `bash scripts/verify.sh` unmodified. If the baseline is red, stop (T1). Tag `checkpoint/start-2` and push the tag.
4. Commit as `docs: store work order 2`, push.

### The loop for every item

1. Read the item's spec in section 5. Write five lines in the progress file: files to touch, tests to add, the main risk.
2. Write the tests first, one per acceptance line. Run them and confirm each fails for the right reason.
3. Implement the smallest change that passes.
4. Run `bash scripts/verify.sh`. For anything touching processes, sockets, files in `HOME` or time, run the new tests three times in a row; one failure in three is a flake and counts as a failure.
5. One commit per item, message `<ID>: <summary>`, body listing the tests added and the new total. Push to `origin/main` only after `VERIFY OK` on that exact tree. If the push is rejected: `git pull --rebase`, verify again, push. Never force.
6. Tag `checkpoint/<ID>` and push the tag. Append one row to the progress file: UTC time, ID, commit, minutes, test total, one line on anything surprising.

S1 to S5 are each built on `wip/<ID>` and fast-forwarded into `main` only after verify passes there. Q1, F3 and X1 may go straight to `main`.

### Blocked protocol

An item is blocked when it passes twice its timebox, or the same failure survives three different fixes. Then: commit what exists to `wip/<ID>` and push; write `docs/BLOCKED_<ID>.md` with what was tried, the last 40 lines of the failing output, your best hypothesis and the decision the owner must take; mark the row blocked; move to the next row that does not depend on it. Items later in the queue that depend on a blocked one are skipped, not faked.

### Rules specific to this order

- **Documentation travels with the code.** Every new command, flag, route or environment variable is documented in `README.md` in the same commit and is covered by the B1 command parser. `readme_has_no_stale_claims` must stay green: the README never says a thing is missing that exists, or exists that does not.
- **New owner routes are owner-only.** Cookie, device session or the local file secret; never a role token. A role token on an owner route is refused with `wrong_credential`, and an owner credential on a role route likewise, as today.
- **No secret in a log, ever.** The H5 test `logs_never_contain_secrets` is extended in the same commit that introduces a new secret: pairing codes, device session tokens, enrolled role tokens. A secret is printed once, to the caller's stdout or HTTP response, and never again.
- **Schema.** No project database changes in this order. `devices.db` (S5) is a new file with its own `schema_version`, created by an additive migration, with a test that opens a fixture file produced by the previous version of that schema once a second version exists. Never edit an applied migration.
- **Process tests.** Real-process tests use `env!("CARGO_BIN_EXE_hboard")`, a temporary `HOME`, `listen: 127.0.0.1:0`, a drop guard that kills the child, and read the first stdout line `listening on <addr>` instead of sleeping. A refusal test must prove the process exits before binding anything.
- **No test binds a non-loopback interface.** Simulate remote peers by injecting `ConnectInfo<SocketAddr>` in router-level tests. The one test that starts a daemon with a non-loopback `listen` expects it to refuse.
- **Timing.** No `sleep` over 2 s in tests; use the injected clock for expiry (pairing codes, sessions).

### Resource hygiene

- Every test and script uses a temporary `HOME` and port 0. Nothing touches the real `~/.hboard` or port 7878.
- Every spawned daemon is killed by a drop guard in tests and by `trap` in scripts. After each verify, `pgrep -f hboard` must show no process of yours.
- Long commands run under `timeout`: 900 s for the suite, 120 s for probes, 30 s for anything else that talks to a process. One `cargo` at a time.
- Every three items run `df -h .`. If `target/` passes 8 GB, `cargo clean` and rebuild. Below 3 GB free: stop condition T4.
- Network: crates.io and GitHub only. No other site, no real LLM, no paid API. Randomised tests print their seed on failure and accept `HBOARD_SEED`.
- A heartbeat line (UTC time, current item) is appended every 30 minutes to `target/overnight/heartbeat2.log`. It is not committed.

## 3 The queue, in dependency order

Eight items, in this order. Timeboxes are ceilings in minutes, not targets; they add up to 515 (8 h 35 min), and a typical item takes a third of its ceiling. The two review fixes F1 and F2 are already merged in `a657ecd` and are not in the queue; F3 is new.

| # | ID | What it delivers | Needs | Box (min) |
| --- | --- | --- | --- | --- |
| 1 | Q1 | Setup and baseline (section 2) | none | 20 |
| 2 | F3 | A gate that passes on a slow machine: signal handlers installed before `listening on`, deterministic shutdown tests | Q1 | 45 |
| 3 | S1 | The embedded app bundle served under `/app/`, with its own headers; folder override; bundle hash in `/v1/status` | F3 | 60 |
| 4 | S2 | `hboard up`; `hboard init` that works from an installed binary | S1 | 90 |
| 5 | S3 | `hboard enroll` through an owner route; token commands go through the daemon when it runs; opt-in autostart in the shim | S2 | 90 |
| 6 | S4 | The real peer address checked on every owner route; refusal to start on a non-loopback listen without the check; `public_url` | S3 | 60 |
| 7 | S5 | Device sessions in `devices.db`; `hboard pair`, `POST /pair`, `hboard devices`; the file secret accepted from loopback only | S3, S4 | 120 |
| 8 | X1 | Clean-clone audit: three full verify runs from a fresh clone, then the evidence section of the report | S1 to S5 | 30 |

Why this order. F3 comes first because every later item is judged by the gate, and S2 starts and stops daemons, which is where the signal race bites. S1 builds the serving mechanism and nothing else depends on it, so a failure there costs the least. S2 and S3 remove the six-step first run. S4 is placed before S5 because pairing is only safe once the daemon checks who is calling. S5 is last of the features because it is the largest and the only one that adds a file format.

If an item is blocked, skip only what depends on it. If S4 is blocked, S5 is skipped as well: device sessions without the peer check would only move the problem.

If the queue is exhausted before hour 10, run the seeded invariant test over seeds 1 to 200, the new real-process tests 20 times each, and `scripts/probe-shim.sh` against a daemon started by `hboard up` in a temporary `HOME`. Fix what they find. Stop early when two consecutive passes find nothing.

## 4 What the code already gives you

Every S step reuses code that exists. These anchors were read in `a657ecd`; line numbers may drift by a few lines. Reuse them; do not write a second copy.

| Need | Where it is | Rule for this order |
| --- | --- | --- |
| Token create, revoke, list, rotate (B8) | `cmd_token` in `crates/hboard/src/main.rs`; token format `hb-<role>-<32 hex>`, only a SHA-256 hash is stored | S3 moves the logic behind an owner route. When a daemon answers, the CLI is a client of it. |
| Origin and Host check (H8) | `origin_ok`, `foreign_origin` in `api/server.rs`; compared with `ApiState.own_addr`, the bound address | S4 extends it with `public_url`. |
| Security headers on every response | `security_headers_mw` and `add_security_headers` | Legacy pages keep them unchanged. `/app/` gets its own, set in S1, never by weakening these. |
| Owner authentication | `ui_authed(state, headers, remote_addr: Option<&str>)`; six call sites, all passing `None` (around lines 274, 585, 747, 877, 960, 1126) | S4 passes the real peer. `call_tool` also calls it only to spot a UI cookie sent to a role route (`wrong_credential`); that detection must stay cookie-only and never depend on the peer. |
| Loopback or tailnet test | `is_loopback_or_tailnet(&str)`, expects an address without a port, splits on `:` | S4 passes `peer.ip().to_string()`. It must also accept IPv4-mapped IPv6 such as `::ffff:127.0.0.1` and refuse `::ffff:8.8.8.8`; add both as tests. |
| Start-up signal | The daemon prints `listening on <addr>` as its first stdout line and flushes it (`main.rs`, near line 792) | S2 waits for it. F3 moves signal registration before it. |
| One daemon per database | H3 `<db_path>.lock`, taken by the daemon only | S2 relies on it; do not add another lock. |
| Status | `GET /v1/status`, owner-only (B5) | S1 adds the bundle hash. |
| Form bodies | `UiBody` extractor (C12) | Any new form route uses it. |
| The file secret | `load_or_create_ui_secret`, `~/.hboard/ui-secret`, mode 600 | Stays the local CLI's credential; S5 limits it to loopback peers. |
| `init` | `cmd_init` copies examples from `env!("CARGO_MANIFEST_DIR")/../..` (`main.rs`, near line 161) | S2 replaces this with files embedded in the binary. |

Two findings from the review that the specs below rely on:

1. **A phone cannot pass the Origin check today.** `own_addr` is the bound address as a string. A page opened as `https://host.tailnet.ts.net` sends that host in `Origin` or `Host`, so every UI POST is refused with 403 `foreign_origin`. This was read from the code, not run. S4 fixes it with a `public_url` setting.
2. **The shutdown path has a race** (F3). Signal handlers are registered inside a future that runs after `listening on` is printed, so a SIGTERM in that window kills the daemon with the default action instead of draining.

## 5 Specs

Each spec says what to build, then the acceptance lines. Write one test per acceptance line before the code. Anything not stated here follows the smaller, reversible option and gets a DN entry.

### F3 A gate that passes on a slow machine (box 45)

The reviewer ran `cargo test -p hboard --test h3_shutdown` six times on a 2-core machine: 4 failures. `verify.sh` itself failed once on the same test. Two causes, both read in the code and reproduced:

1. **A signal race in the daemon, not only in the test.** `wait_shutdown_signal()` registers its SIGTERM handler when the future is first polled, which happens after `listening on <addr>` is printed. A SIGTERM in that window takes the default action and the process dies by signal 15 instead of draining and exiting 0. `sigterm_exits_zero_and_checkpoints_wal` fails this way (`exit status: unix_wait_status(15)`). The same race will bite `hboard up` and any service manager that stops a daemon right after start.
2. **A timer-based drain test.** `sigterm_during_requests_completes_and_exits_zero` sends SIGTERM after a fixed 30 ms and then requires at least 10 of 20 requests to have completed; under load only 4 did.

Build:

- In `run_daemon`, create the SIGTERM and SIGINT streams before binding the listener, so they exist before `listening on` is printed. Pass them to the shutdown future. If registration fails, log one warning line and continue with Ctrl-C only, as today.
- Rewrite the drain test so it does not depend on timing: open the connections first, fire the requests, send SIGTERM only after the first response has arrived (an event, not a sleep), and count only requests whose send began before the signal. Assert that every response that started is complete and well formed, that no connection is reset mid-response, and that at least one request completed. Remove the `ok >= 10` arithmetic. This changes an existing assertion: record before and after in Deviations.
- Add `sigterm_right_after_listening_line_exits_zero`: 20 fresh daemons, each sent SIGTERM the instant its first stdout line is read; all 20 exit with status 0. Run it against the old code first; if it does not fail there in three batches, say so in a DN entry and keep it as a regression guard.
- Search `crates/hboard/tests/*.rs` for other fixed `sleep` calls above 20 ms that sit before an assertion about counts or ordering. List them in the report. Fix only those with the same flaw, one line each in Deviations.

Acceptance:

- `cargo test -p hboard --test h3_shutdown` passes 30 times in a row. Also 10 times pinned to one core with `taskset -c 0` when `taskset` exists; say in the report if it does not.
- Three consecutive `bash scripts/verify.sh` runs print `VERIFY OK`, unmodified.
- No other test is weakened or deleted.

### S1 The embedded app bundle under /app/ (box 60)

The daemon serves a static bundle from its own binary, on its own port and origin, with headers suited to scripts. Today `/` keeps serving the existing pages; only `/app/` is new. No Exact code, no Bun, no Node.

Build:

- `app/README.md` explaining that `app/dist/` is where a built web app goes and that nothing builds it yet. `app/placeholder/index.html` and `app/placeholder/assets/placeholder-<8 hex>.js`: a plain page that loads the script, no network access, no data. `app/dist/` is added to `.gitignore`.
- `crates/hboard/build.rs` using only the standard library: use `app/dist` when it contains `index.html`, else `app/placeholder`; walk the folder; write `$OUT_DIR/app_bundle.rs` with a static table of `(path, bytes)` built from `include_bytes!` with absolute paths; print `cargo:rerun-if-changed` for both folders. A build script is not a dependency; adding any build-dependency is.
- The bundle hash is computed at start-up with the SHA-256 code already in the tree, over sorted path and bytes, and shown as the first 16 hex characters.
- Content types from one in-tree table: html `text/html; charset=utf-8`, js and mjs `text/javascript; charset=utf-8`, css, json and map `application/json`, svg, png, jpg, webp, ico, woff2, webmanifest `application/manifest+json`, txt, wasm `application/wasm`; anything else `application/octet-stream`.
- Routes: `GET /app` answers 308 to `/app/`. `GET` and `HEAD` on `/app/` and `/app/{*path}`; other methods 405. A path with no extension that is not a file serves `index.html` with 200; a path with an extension that is not a file is 404.
- Path safety: reject any path containing a `..` segment, an empty segment, a backslash, a NUL, or any percent-encoded form of those, after one round of decoding and again after a second one. Answer 404, never 400, and never reveal why.
- Folder override: when `HBOARD_APP_DIR` is set, files are read from that folder on every request, with the same path rules, after canonicalising and checking the result stays inside the folder (a symlink pointing out is 404). If the variable is set and the folder has no `index.html`, refuse to start with a configuration error that names the variable (add it to the B3 catalogue). Silent fallback hides mistakes.
- Headers on `/app/` responses, set by the app route and not weakened anywhere else: `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'`, plus `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. Keep the policy in one constant with a comment that S6 will tighten or extend it after the Exact spike. `index.html` and the fallback: `Cache-Control: no-cache` with an `ETag` built from the bundle hash and path, and a 304 on `If-None-Match`. A file whose name carries a hash of 8 or more hex characters before the extension: `Cache-Control: public, max-age=31536000, immutable`. Everything else: `no-cache`. The middleware that adds `Cache-Control: no-store` today must leave `/app/` responses alone, by an explicit check on the path prefix, not by a global change.
- The bundle needs no login to load, because the app has to load before it can ask for one. It therefore contains no data and no secret, ever. State this in `app/README.md`.
- `GET /v1/status` gains `"app": {"source": "placeholder" | "dist" | "dir", "hash": "<16 hex>"}`. Additive; every existing status test stays green.

Acceptance:

- A fixture bundle (one html, one hashed js, one css, one svg, one png) is served with the right content type for each extension.
- These all answer 404 and never return file content: `/app/../v1/status`, `/app/%2e%2e/%2e%2e/etc/passwd`, `/app/..%2f..%2fetc%2fpasswd`, `/app/%252e%252e/x`, `/app/assets/..%5c..`, `/app//etc/passwd`, `/app/%00`.
- With `HBOARD_APP_DIR` pointing at a temp folder: a file edited between two requests is seen by the second; a symlink to `/etc/passwd` inside it is 404; a missing `index.html` makes the daemon refuse to start.
- The `/app/` CSP equals the constant above byte for byte; `/` and `/login` still carry today's CSP byte for byte and `no-store`; a hashed asset has `immutable` and no `no-store`; `If-None-Match` gives 304.
- Every `/v1/*` route behaves as before: all existing tests stay green.
- A build with `app/dist` absent works and `status` reports `placeholder`.

### S2 `hboard up`, and `init` without the source tree (box 90)

One command starts the daemon, or attaches to the one that runs, and prints where it is.

Build:

- **`init` from the binary.** Extend the `build.rs` of S1 to embed every file under `examples/hboard/` and write them from the binary. Placement and behaviour stay exactly as `cmd_init` has them today: the example tree is created only when the target does not exist, `daemon.yaml` is written from `DaemonConfig::default()` only when absent, nothing is ever overwritten. `CARGO_MANIFEST_DIR` must not appear in `crates/hboard/src` any more; a source-grep test enforces it, in the style of the dependency rules.
- **A discovery file.** After binding, the daemon writes its real address to `~/.hboard/daemon.addr` (mode 600, one line) and removes it on graceful exit. A stale file is harmless: it is only trusted after the address answers. URL resolution everywhere (`up`, `enroll`, `status`, `file`, `token`) becomes: `--url`, then `HBOARD_URL`, then `daemon.addr` if it answers, then `listen` from `daemon.yaml`, then `http://127.0.0.1:7878`. This is what makes `listen: 127.0.0.1:0` testable end to end. If it threatens the timebox, drop it, record a DN entry, and let the tests pick a free port instead.
- **`hboard up [--foreground] [--json]`.**
  1. Run the same initialisation as `init` for anything missing. Never overwrite.
  2. Probe the resolved URL with `GET /v1/status` using the file secret. 200 with the HBoard JSON shape means attach: print the line below with `started: false` and exit 0. Connection refused means start. Any other answer (another service, or an HBoard that refuses our secret) means exit 3 with a message naming the address; start nothing.
  3. Start: spawn the current executable with `daemon`, in its own process group so Ctrl-C in the terminal does not stop it, with stdout and stderr appended to `~/.hboard/daemon.log` (mode 600). Record the log's length first, then poll it every 50 ms for up to 10 s for a new `listening on <addr>` line. If the child exits first, print the last 20 log lines and exit 1.
  4. On success print `HBoard <version> is running at http://<addr>/` then `log: <path>` then `sign in: open the address; on this machine the secret in <path to ui-secret> works. To pair another device later: hboard pair`. With `--json` print `{"url", "pid", "started", "version"}` and nothing else. S5 changes the last line; leave a comment where.
  5. `--foreground` runs the daemon in this process, exactly like `hboard daemon`, printing the same `is running at` line after `listening on`. It exists for service managers and for logs on a terminal.
- The one-daemon-per-database rule stays H3's lock. `up` adds no lock of its own.

Acceptance (real processes, temporary `HOME`, `listen: 127.0.0.1:0`, polling with 50 ms ticks and a 10 s ceiling, no longer sleeps):

- `up` on an empty `HOME` creates the config and the example tree, starts a daemon, prints the URL, and `GET /v1/status` with the file secret answers 200.
- A second `up` attaches: same URL, `started: false`, same pid, still exactly one daemon process.
- After `kill -9` of the daemon, `up` starts a new one (the OS released the lock).
- A plain TCP listener that answers `HTTP/1.1 200` with a short body, configured as `listen`, makes `up` exit 3 and start nothing.
- A corrupt `daemon.yaml` makes `up` exit 1 and print a log tail that contains the configuration error.
- `up` returns and the daemon keeps answering; killing the process group of the `up` process does not stop it.
- `up --foreground` prints the URL line and exits 0 on SIGTERM.
- A copy of the release binary in an empty temp directory runs `init` successfully, and `validate` passes on the result.
- Nothing outside the temporary `HOME` is written. The README documents `up`, `--foreground`, `--json`, exit codes 0, 1, 3, and the URL resolution order.

### S3 `hboard enroll`, and tokens through the daemon (box 90)

Turn the three-command, three-variable agent setup into one command, and stop the CLI from being a second writer while a daemon runs.

Build:

- **Owner routes** (owner credential as `ui_authed` accepts it today; S4 and S5 tighten it for every route at once):
  - `POST /v1/owner/tokens` with `{role, machine, project?}` returns `{token, role, machine, project}`; the token appears in this response only.
  - `GET /v1/owner/tokens?project=` lists role, machine, project, created, last seen, revoked. Never a token, never a hash.
  - `POST /v1/owner/tokens/revoke` and `POST /v1/owner/tokens/rotate` with `{role, machine, project?}`.
  - They share the code of `cmd_token`: move the logic into functions both the routes and the direct path call. Error codes and semantics stay what the CLI has today (unknown role, project required when several are configured, revoke leaves held leases as B8 defined). JSON bodies; POSTs pass the H8 Origin and Host check; a role token gets `wrong_credential`.
- **CLI as a client.** `token create|revoke|list|rotate` first resolves the URL (S2). If a daemon answers, they call the routes and print exactly what they print today, including the single `token: hb-...` line. If none answers, they use the database directly as today. `--direct` forces the database path, and prints a warning to stderr when a daemon answers. The direct path emits one JSON log line `{"event":"direct_db"}` to stderr so tests can see it.
- **`hboard enroll <role> --machine <name> [--project p] [--harness claude-code|codex|none] [--dir <path>] [--rotate] [--env-file <path>] [--json]`.**
  1. Needs a reachable daemon; otherwise exit 2 with `start it with: hboard up`.
  2. Creates the token through the route. If role and machine already have one: exit 4 `exists`, with the hint to pass `--rotate`. With `--rotate`, rotates instead.
  3. Writes the harness files into `--dir` (default the current directory), reusing the functions behind `grants` and `mcp-config`, never duplicating their text. Existing files are kept and reported as `kept`.
  4. Prints the environment block once, in bash form and in fish form: `HBOARD_TOKEN`, `HBOARD_URL`, `HBOARD_PROJECT`. With `--env-file` it writes that block to a mode 600 file and prints only the path, never the token.
- **Autostart in the shim.** With `HBOARD_AUTOSTART=1`, `hboard mcp` that finds no answer at `HBOARD_URL` runs the same code path as `hboard up`, only when the URL's host is `127.0.0.1`, `::1` or `localhost` and `~/.hboard/daemon.yaml` exists in this `HOME`. It writes one line to stderr, `hboard: started daemon at <url>`; stdout belongs to the MCP protocol and gets nothing extra. Without the variable, behaviour is byte for byte today's. The loopback decision is its own small function with unit tests.

Acceptance:

- An enrolled token passes the shim probe: an `initialize` and `tools/list` through `hboard mcp` succeed.
- A role token on each new owner route gets 401 `wrong_credential`; no credential gets 401; a foreign Origin on a POST gets 403 `foreign_origin`.
- While a daemon runs, `token create`, `list`, `revoke` and `rotate` leave no `direct_db` line; with `--direct` the line appears.
- Enrolling twice: the second exits 4. With `--rotate`, the old token is refused on its next call with `bad_token`.
- Files already present are kept and the content of a kept file is unchanged.
- The list route's body never contains `hb-` followed by hex, and never a hash. Extend `logs_never_contain_secrets` with an enrolled token.
- Autostart: the first request through a shim with `HBOARD_AUTOSTART=1` in a temporary `HOME` starts a daemon; a second shim attaches; without the variable the failure is the same error as today. The remote-host case is a unit test of the decision function; no test contacts a non-loopback address.
- The README documents `enroll`, `--direct`, the owner routes, `HBOARD_AUTOSTART`.

### S4 The real peer address, `public_url`, and a refusal to listen publicly (box 60)

Today the loopback-or-tailnet check never runs, because every call passes `None`. After S4 it runs on every owner and UI route, and the daemon refuses to listen where that check could not protect it.

Build:

- Serve with `into_make_service_with_connect_info::<SocketAddr>()`. Every handler that calls `ui_authed` takes `ConnectInfo<SocketAddr>` and passes the peer. Canonicalise before testing, so `::ffff:127.0.0.1` is loopback and `::ffff:8.8.8.8` is not.
- One function `peer_allowed(IpAddr) -> bool`: loopback (the whole `127.0.0.0/8` and `::1`), tailnet `100.64.0.0/10`, tailnet `fd7a:115c:a1e0::/48`. `is_loopback_or_tailnet` becomes a thin wrapper or goes away. The failing case answers 403 `source_not_allowed` with the usual rule and next fields.
- **Which routes.** Every UI and owner route: `/`, `/login`, `/logout`, `/v1/needs-you`, `/v1/board`, `/v1/records` (POST), `/v1/records/{id}`, `/v1/approvals/{id}/decide`, the three `/v1/holds/{target}/...` routes, `/v1/events`, `/v1/status`, the owner routes of S3, and `/app/` is excluded (it is static and public). `/v1/call/{tool}` is not peer-gated: it takes role tokens only, and the listen rule below keeps it on private networks. Say so in the threat model.
- **`public_url`** in `daemon.yaml`: optional, an `http` or `https` URL with a host and no path or query. The config validator rejects anything else with a B3-style error. `origin_ok` accepts the bound address and the host of `public_url`, nothing else; a right host with a wrong port is refused. Without it, a page opened under a tailnet name is refused today, and `doctor` warns when `listen` is not loopback and `public_url` is unset.
- **Cookie flags.** When `public_url` is `https`, the UI cookie and its logout expiry carry `Secure`.
- **The listen rule.** Before binding, the daemon accepts `listen` only if its address is loopback or a tailnet address. `0.0.0.0` and `::` need an explicit `listen_all_interfaces: true`; any other address is refused. Refusal prints a configuration error (new catalogue code `listen_not_private`) with the fix, exits non-zero and binds nothing. A decision function `check_listen(addr, flag)` is unit-tested; no test binds a non-loopback interface.
- **Failed logins.** H8 left this open. After 5 failed `/login` attempts from one peer address within 60 s the answer is 429 with `Retry-After`; a success resets it. The table is bounded at 1024 addresses, evicting the oldest. Use the injected clock. Reuse the H2 limiter if it fits; record the choice in a DN entry.
- Update `docs/THREAT_MODEL.md` and the M6 row of `docs/CONFORMANCE.md`: the source check moves from out of scope to implemented, with what it does and does not cover. Do not claim more than the tests prove.

Acceptance:

- Each route in the list above, called with a valid owner cookie from `8.8.8.8`, `192.168.1.5` and `::ffff:10.0.0.1`, answers 403 `source_not_allowed`; from `127.0.0.1`, `127.0.0.2`, `100.64.1.2` and `fd7a:115c:a1e0::1` it passes. The test builds its route list from a table that names every route, and a second test greps `crates/hboard/src` and fails if any `ui_authed(` call still passes `None`.
- Boundaries: `100.63.255.255` no, `100.64.0.0` yes, `100.127.255.255` yes, `100.128.0.0` no, `fd7a:115c:a1e1::1` no.
- `Origin: https://host.tailnet.ts.net` is accepted for a POST only when `public_url` names that host; `https://evil.example` and a right host on a wrong port are 403 `foreign_origin`.
- A UI cookie sent to `/v1/call/join` still gets `wrong_credential` from every peer.
- `listen: 0.0.0.0:0` without the flag: the daemon exits non-zero within 2 s, prints no `listening on` line, and a port scan of the process finds nothing bound. `check_listen` unit tests cover loopback, tailnet, `0.0.0.0` with and without the flag, and a private LAN address (refused).
- Five bad logins from one peer give 429 with `Retry-After`; a sixth after the clock advances 60 s is processed; a good login resets the counter; the table stops growing at 1024.
- With `public_url` on `https`, the cookie has `Secure`; without it, not.

### S5 Device sessions and pairing (box 120)

A phone must never hold the master secret. Each device gets its own session, which can be listed and cut off on its own.

Storage: `~/.hboard/devices.db`, mode 600, created by the daemon only, through the existing storage pattern: the trait in `hboard-core`, the SQLite implementation in `hboard-sqlite`, so `rusqlite` stays in one crate. Tables: `meta(schema_version)`, `devices(id, label, token_hash UNIQUE, created_at, last_seen, revoked_at NULL)`, `pair_codes(code_hash PRIMARY KEY, label, created_at, expires_at, used_at NULL)`. Only SHA-256 hashes are stored. The file is not a project database, so backup, restore and export leave it out.

Build:

1. **Create a code.** `POST /v1/owner/pair-codes` with an optional label returns a random 128-bit code once; it expires 300 s after creation, by the injected clock. `hboard pair [--label ..] [--qr|--no-qr]` calls it and prints the link `<base>/pair?code=<code>`, where `<base>` is `public_url` if set, else the resolved URL.
2. **Two-step pairing, so link scanners cannot burn a code.** `GET /pair?code=..` only shows a confirmation page with a form. `POST /pair` consumes the code: one atomic `UPDATE ... WHERE used_at IS NULL AND expires_at > now`, success only when exactly one row changed. The request passes the Origin check, the peer check of S4 and the failed-attempt limiter. The query string never appears in any log line; add that to `logs_never_contain_secrets`.
3. **The session.** A successful `POST /pair` creates a device row with a random 256-bit token (hex), stores its hash, and returns it. For a browser (form post or `Accept: text/html`): `Set-Cookie: hboard_ui=<token>; HttpOnly; SameSite=Strict; Path=/` (plus `Secure` per S4) and a 303 to `/`. For JSON: `{token, device_id}`, once, for native clients that will send `Authorization: Bearer <token>`.
4. **One authentication function for owner routes**, replacing `ui_authed`, returning who called: (a) a device session, by cookie or bearer, matched by hash against an in-memory set of active hashes that the create and revoke handlers update synchronously, so a revoked device is refused on its very next call; `last_seen` is written at most once per 60 s per device; (b) the file secret, accepted only when the peer is loopback, with the exact wire format today's CLI uses (`hboard_ui=<secret>` as a cookie), so `hboard file` and the existing tests keep working. A role token on an owner route stays `wrong_credential`.
5. **`/login`.** From a loopback peer with the file secret it works as before, but the cookie it sets is now a new device session labelled `this browser`: the cookie never again contains the file secret. From any other peer the file secret is refused with 403 `pair_required` and the next step `run hboard pair on the host`.
6. **Manage.** `GET /v1/owner/devices` lists id, label, created, last seen, revoked; never a hash or token. `POST /v1/owner/devices/{id}/revoke`. CLI: `hboard devices` prints a table; `hboard devices revoke <id-or-label-prefix>` refuses an ambiguous prefix.
7. **Idle expiry.** A session unused for `device_idle_days` (default 90) is refused. Config key, validator rule, injected clock.
8. **QR.** With `--qr` (the default when stdout is a terminal and `qrencode` is on `PATH`), run `qrencode -t ANSIUTF8 -o -` and give the link on standard input, so it is not in the process list. If the installed `qrencode` cannot read standard input, pass the link as an argument and record the leak in a DN entry; the code lives five minutes and works once. The link is always printed as text as well. If `qrencode` is absent, say so in one line and print the link. No crate.
9. **Update S2's last line.** `hboard up` ends with `Pair a device: hboard pair`. It never mints a code by itself.
10. **Doctor and docs.** `hboard doctor` checks `devices.db` mode and readability and reports the number of active devices. README: the first-run story becomes `hboard up`, then open the URL on the same machine, or `hboard pair` for another device. `docs/THREAT_MODEL.md`: stolen device (revoke), intercepted code (5 minutes, once, source check), CSRF on `/pair` (Origin check and confirmation form), and the fact that `devices.db` and `ui-secret` are the two secrets on the host.

Acceptance:

- A code works once: the second `POST /pair` is 403 `bad_code`. It is valid at 299 s and refused at 300 s on the injected clock.
- 20 concurrent `POST /pair` with one valid code: exactly one succeeds.
- `GET /pair?code=..` does not consume the code.
- A revoked device, by cookie and by bearer, is refused on its next call. A device idle past `device_idle_days` is refused.
- The cookie set by `/login` and by `/pair` never equals the contents of `ui-secret`. The file secret from a non-loopback peer is 403 `pair_required`; from loopback it still works, and the C11 `hboard file` tests stay green untouched.
- A role token on every new owner route is `wrong_credential`.
- The bytes of `devices.db` contain neither a code nor a token. The file is mode 600. `schema_version` is 1, with a fixture file generated by a committed script, as for every migration.
- Five bad pairing attempts from one peer give 429; the list route never contains a hash.
- A fake `qrencode` script on a temporary `PATH` receives the link on standard input and not in its arguments; with no `qrencode` the link is printed alone.
- `logs_never_contain_secrets` covers codes, session tokens and the pairing query string.

### X1 Clean-clone audit (box 30)

This replaces the R1 skipped last night, for this order's work only.

- Clone `origin/main` fresh into a temporary directory with its own `CARGO_TARGET_DIR`, under a temporary `HOME`. Run `bash scripts/verify.sh` three times in a row, unmodified, on the final commit. Record each `VERIFY OK` line.
- On the same clone, run `h3_shutdown` and every real-process test added in S2, S3 and S5 20 times each, and the seeded invariant test over seeds 1 to 200. Any failure is a defect of the item that added the test, fixed there.
- Run `scripts/probe-shim.sh` against a daemon started by `hboard up` in a temporary `HOME`.
- Write the evidence section of the report with the three lines and the counts.

## 6 Stop conditions

The run ends at hour 10 or at one of these conditions. In every case it leaves a green `main`, the pushed `wip/` branches, an up-to-date progress file and the report. Stop conditions are numbered T1 to T10 here so they are not mistaken for the steps S1 to S5.

| Code | Condition | Action |
| --- | --- | --- |
| T1 | The baseline is red at start for any reason other than a failure inside `h3_shutdown`, or setup cannot be finished in 30 minutes | Stop. Write the report with what you saw. Change nothing else. A failure only inside `h3_shutdown` is F3's known defect: go straight to F3. |
| T2 | `main` is red after a push and not fixed within 20 minutes | `git revert` the offending commits, verify, push. If still red, stop. |
| T3 | The same failure survives three different fixes, or an item passes twice its box | Blocked protocol (section 2), next item that does not depend on it. |
| T4 | Free disk below 3 GB after `cargo clean` | Stop and hand off. |
| T5 | An item needs a locked step (S6 to S10, N6, N7, N9, N13), a dependency of any kind, a secret, a real network service or a paid API | Skip it, write the reason in the progress file, next item. |
| T6 | This order and work order 1 or prompt 3 contradict each other, or two decisions cannot both hold | This order decides sequence, authorisation and rules; prompt 3 decides what an older step does. If that does not settle it, skip the item and record it. |
| T7 | The current time is at or past the target end | Hand-off (section 8). |
| T8 | The queue is exhausted before hour 10 | The extra passes at the end of section 3. |
| T9 | Tooling is dead: `cargo` or `git` unusable, or pushes failing for 30 minutes | Keep local commits, write the report locally, stop. |
| T10 | A spec forces a choice that would weaken who may call what: an extra credential, a route that skips the owner check, a wider source range, a secret that persists in a new place | Do not choose. Write `docs/BLOCKED_<ID>.md` with the options and what each would allow, and move on. |

## 7 What you never do

- Force-push, rewrite pushed history, move or delete a tag, or `git reset --hard` anything already pushed.
- Commit or push on a tree where `bash scripts/verify.sh` did not print `VERIFY OK`.
- Add a dependency of any kind: a crate, a dev-dependency, a **build-dependency**, a tool pulled by a script, or a raised minimum Rust version. `qrencode` is used only if the owner already has it; never install it, and tests use a fake script.
- Touch the real `~/.hboard`, bind port 7878 or any non-loopback interface in a test, or contact any service other than crates.io and GitHub.
- Install or run Exact, Bun, Node or any mobile toolchain, or start S6 to S10 in any form, including a design or a stub.
- Edit decisions D1 to D10 of prompt 3, the text of earlier work orders, or an applied migration; unlock N6, N7, N9 or N13; remove an experimental flag; change the default set of 10 MCP tools.
- Weaken the strict CSP or `no-store` on the existing pages, or widen the source range beyond loopback and the two tailnet ranges.
- Print or log a secret: a role token outside its one response, a pairing code, a device session token, the contents of `ui-secret`. Never put a secret in a URL that is logged.
- Choose a licence, publish a crate, create a release or a GitHub Action, change repository settings.
- Weaken, delete or loosen an existing test to make something pass. Changing an assertion needs a line in Deviations with the before and after, as F3 requires. `#[ignore]` needs a reason string and a line in the report.
- Remove `readme_has_no_stale_claims` or let the README describe something that does not exist.
- Write "tested", "fixed", "removed" or "documented" about anything you did not run or open. See the claims check in section 8.

## 8 The report, and what the owner checks next

Write `docs/OVERNIGHT_REPORT_2.md`, with the same seven parts as every report, filled for this run, plus a time log and the blocked list.

1. **Done.** One table: ID, commit, tests added, minutes. Items merged, parked on `wip/`, skipped.
2. **Evidence.** The `VERIFY OK` line of every X1 run; the 20-run counts; the output of `hboard up`, `hboard enroll`, `hboard pair --no-qr` and `hboard devices` from a temporary `HOME`, with the secrets cut out; the `cargo tree` proofs; start and end UTC.
3. **Test matrix.** Per item, the tests added and their layer: unit, engine, HTTP, real process, seeded random.
4. **Not tested.** Everything that needs a real phone, a real tailnet, a non-loopback interface, a browser, a real `qrencode`, or a real agent harness. This part is never empty on honest work.
5. **Decisions.** Every DN entry from DN-11 on, with the reason in one line.
6. **Deviations.** Every departure from this order, every changed assertion with its before and after, every renamed error message, every ignored test.
7. **Next step.** The one thing the owner should do first, then the next two.

**Claims check.** The review of the previous night found a report line saying a block was removed from the README when the commit had not touched that file. Before the report is final, take every sentence that says something was changed, removed, added or documented and verify it against `git show --stat <commit>` or by opening the file. Put the check at the end of the report as a short list, one line per claim, with the command used. A claim you cannot verify is deleted or moved to Not tested.

Then two short additions: Blocked and skipped (ID, reason, branch, `BLOCKED_<ID>.md`), and Owner's first 30 minutes, with the commands below in order and what each is expected to print.

```fish
git pull --ff-only
git log --oneline checkpoint/start-2..HEAD | wc -l
bash scripts/verify.sh
cat docs/OVERNIGHT_REPORT_2.md
ls docs/BLOCKED_*.md
cargo build -q
set h (mktemp -d)
env HOME=$h target/debug/hboard up
env HOME=$h target/debug/hboard enroll builder --machine laptop-a --dir $h/work
env HOME=$h target/debug/hboard pair --no-qr
env HOME=$h target/debug/hboard devices
env HOME=$h target/debug/hboard doctor
pkill -f "hboard daemon"; rm -rf $h
```

The field test with real agents (`docs/FIELD_TEST.md`) is still the owner's, and nothing in this run replaces it. Neither does it replace a first look from a real phone over the tailnet. State both in the report.