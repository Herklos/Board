<h1 align="center">HBoard</h1>

<p align="center">
  <strong>A pull-based work hub for AI coding agents.</strong><br>
  Your Claude Code, Codex CLI and friends join a board, claim a step, ship it,<br>
  and a <em>different</em> model checks the work. You approve what matters from a web page.
</p>

<p align="center">
  Self-hosted &middot; one binary &middot; SQLite &middot; MCP over stdio &middot; workflows are YAML, enforced by code
</p>

---

## What it is

You already run agent sessions on several machines and with several providers.
HBoard is the thing they all report to. It does not start agents and holds no
provider credentials. **You open the sessions; they pull work.**

```
 Computer A                                  Computer B (tailnet)
 +--------------------------------+          +----------------------+
 | Claude Code  (builder)         |          | Codex CLI (reviewer) |
 |      | stdio MCP               |          |      | stdio MCP     |
 |  hboard mcp  (shim)            |          |  hboard mcp (shim)   |
 |      | HTTP + role token       |          |      |               |
 |  hboard daemon <---------------+--tailnet-+------+               |
 |   engine · sweeper · web UI    |          +----------------------+
 |   SQLite                       |                      ^
 +--------------------------------+                      |
              ^                                   you, in a browser
              +---------------- approvals -------------- +
```

- **Pull, not push.** A session joins, calls `claim_next`, works, calls `submit`. Nothing is
  pushed into a session you did not open.
- **An independent verifier.** The step is accepted by a different session of a *different
  model family*. The builder can never verify itself, and `claude` cannot sign off on `claude`.
- **Workflows are data.** Roles, flows, loops and guards live in `.hboard/*.yaml`. Each run is
  pinned to the workflow snapshot it started with.
- **Humans approve, agents cannot.** Approvals exist only in the web UI behind a secret cookie.
  No MCP tool can grant one.
- **Built for restarts.** One writer (the daemon), every move atomic in one SQLite transaction,
  idempotency keys on every call, leases with a sweeper, and kill-the-process crash tests with
  injected failpoints.

> **Status: v0, under active development.** The engine, the shim, the daemon and the web app
> (served under `/app/`, reachable from a phone browser) are tested, including with a real Chrome. It has
> **not yet been driven by a real Claude Code or Codex session on two machines**: that field
> test is the next milestone (`docs/FIELD_TEST.md`). Open gaps are listed in
> `docs/KNOWN_GAPS.md` and planned work in `docs/BACKLOG.md`. Treat it as a serious prototype.

## Install

You need a recent stable Rust toolchain, `git`, and a C compiler (SQLite is bundled).
To get the web app, you also need the pinned Bun described in [app/README.md](app/README.md).

```sh
git clone https://github.com/Herklos/Board.git
cd Board
bash app/scripts/setup.sh      # the pinned UI toolchain
bash app/scripts/build.sh      # builds app/dist
cargo install --path crates/hboard --locked
hboard --version
```

The order matters: the UI is embedded into the binary when Cargo builds it. Without
`app/dist/index.html` the binary embeds a placeholder page that says the app was not built;
`hboard doctor` and `hboard status` warn about it. See [The app bundle under /app/](#the-app-bundle-under-app).

fish and bash both work for everything below.

## Usage

### 1. Set up a project

```sh
cd your-repo
hboard init        # writes .hboard/ (roles, teams, workflows, skills) and ~/.hboard/daemon.yaml
hboard validate    # prints OK, or every file:line problem
```

### 2. Start the daemon

```sh
hboard up           # start the daemon (or attach to the one that runs) and print its URL
hboard up --json    # print {"url","pid","started","version"} only
hboard up --foreground   # run the daemon in this process (service managers, terminal logs)
hboard daemon      # serves http://127.0.0.1:7878 ; run it from the repo root
hboard daemon --check   # validate the config and build the engine, then exit
```

`hboard up` creates anything missing (the `.hboard/` tree from the embedded examples, and
`~/.hboard/daemon.yaml`) without overwriting, probes the resolved URL, then either attaches
(`started: false`) or spawns
`hboard daemon` in its own process group with logs appended to `~/.hboard/daemon.log` (mode
600). Exit codes: `0` started or attached, `1` the daemon died at start (a log tail is
printed), `3` the resolved address answers but is not this daemon (nothing is started), `2`
commands that need a running daemon found none (`hboard enroll`). After binding, the daemon
writes its real address to `~/.hboard/daemon.addr` (mode 600, removed on graceful exit).

URL resolution everywhere (`up`, `enroll`, `status`, `file`, `token`): `--url`, then
`HBOARD_URL`, then `daemon.addr` if the address answers, then `listen` from
`~/.hboard/daemon.yaml`, then `http://127.0.0.1:7878`.

It binds to `127.0.0.1` by default. To reach it from another machine, put it on a tailnet
and set `listen` in `~/.hboard/daemon.yaml` yourself; do not expose it to the internet.
With a wildcard `listen` (`0.0.0.0`/`::`, needs `listen_all_interfaces: true`), `hboard up`
never prints `http://0.0.0.0:...` — with no `public_url` it prints a next line asking you to
set `public_url` to the address other devices use; `hboard doctor` warns about the same.

### Pair a phone

One daemon on the host, one phone on the same tailnet:

```sh
# ~/.hboard/daemon.yaml on the host:
#   listen: 0.0.0.0:7878
#   listen_all_interfaces: true
#   public_url: http://<tailnet-address-of-the-host>:7878
hboard up                # starts the daemon and prints the public_url address
hboard pair              # run on the host: prints the pairing link and a QR on a terminal
```

Open the printed link (or scan the QR) on the phone and confirm the pairing. The phone gets a
device session. At the `public_url` address, `/` opens the app at `/app/`. On a wildcard listen, the daemon
also accepts UI posts from `127.0.0.1`, `localhost` and `[::1]` on the same port, so the host
itself can use the UI over loopback. Every non-loopback, non-tailnet peer gets
`source_not_allowed` (403) on every route, and every cross-site POST gets `foreign_origin`.

### 3. Mint a token per role and generate each harness's settings

```sh
hboard token create --role builder  --machine laptop-a     # shown once, store it
hboard token create --role reviewer --machine laptop-b

hboard grants builder  --harness claude-code --out builder.settings.json
hboard grants reviewer --harness codex       --out reviewer.toml
hboard mcp-config --harness claude-code      # .mcp.json entry that runs `hboard mcp`
hboard mcp-config --harness codex            # TOML [mcp_servers.hboard] block
```

Or all of it in one command while the daemon runs — `enroll` creates the
token through the daemon's owner route, writes the harness file into `--dir`
(existing files are kept and reported as `kept`), and prints the environment
block once, in bash and fish form:

```sh
hboard enroll builder --machine laptop-a --harness claude-code --dir .
```

With `--env-file agent.env` the block goes to a mode 600 file and only the
path is printed; with `--json` you get one JSON object. The token itself is
shown exactly once and is never written into a file. Enrolling a
role/machine that already has a token exits 4 with a `--rotate` hint; with
`--rotate` the old token is replaced and refused on its next call. With no
daemon running, `enroll` exits 2 and says `start it with: hboard up`.

`hboard token create|revoke|list|rotate` call the daemon's owner routes
(`POST /v1/owner/tokens`, `GET /v1/owner/tokens`, `POST
/v1/owner/tokens/revoke`, `POST /v1/owner/tokens/rotate`; UI cookie only, a
role token gets `wrong_credential`) whenever a daemon answers at the resolved
URL, and print exactly what they printed before. With no daemon — or with
`--direct` — they use the database directly and emit one
`{"event":"direct_db"}` line on stderr. The list route returns role, machine,
project, created, last seen and revoked — never a token, never a hash.

With `HBOARD_AUTOSTART=1`, `hboard mcp` starts the daemon itself when nothing
answers at a loopback `HBOARD_URL` (`127.0.0.1`, `::1` or `localhost`) and
`~/.hboard/daemon.yaml` exists: one line on stderr
(`hboard: started daemon at <url>`), stdout stays pure MCP.

### 3b. File work

```sh
hboard file --kind task --title 'Ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task
```

This posts to the daemon's `POST /v1/records` with the UI secret from
`~/.hboard/ui-secret` (role tokens are refused on that endpoint). The same
action is the new-item form in the app after logging in. `--url` or
`HBOARD_URL` selects a non-default daemon. When no daemon answers, `file`
exits 2 and prints `start it with: hboard up`, like the other daemon-needing
subcommands (`status`, `pair`, `devices`, `enroll`).

The generated files are a **guardrail, not a security boundary** (for example, the reviewer
cannot edit files, but use the harness sandbox for real isolation).

### 4. Open the sessions

```sh
# computer A
HBOARD_TOKEN=<builder token> claude --settings builder.settings.json

# computer B
HBOARD_URL=http://<daemon-address>:7878 HBOARD_TOKEN=<reviewer token> codex --config reviewer.toml
```

Each session follows the role's skill in `.hboard/skills/` (`plan`, `build`, `verify`).

### 5. Drive it from the browser

Open `http://127.0.0.1:7878/`; it redirects to the app at `/app/`. On the same machine, the login secret in
`~/.hboard/ui-secret` works. To use the UI from another device (phone, tablet,
another laptop over the tailnet), pair it first:

```sh
hboard pair                 # prints a link (and a QR code on a terminal); open it on the other device
hboard pair --label phone --no-qr
hboard devices list          # paired devices: id, label, created, last seen, revoked
hboard devices revoke dev-1a2b3c4d   # refuse that device on its next request
```

A pairing code is valid for 5 minutes, works exactly once, and only its SHA-256
hash is stored in `~/.hboard/devices.db` (mode 600). Opening the printed link
redirects to `/pair` and keeps the code in a short-lived cookie for that page
only. The confirmation form posts the code, and the cookie is removed. A link with no code
answers 400, and a code that is used, expired or unknown answers 403; both show a notice page
with a link back to `/app/`. Logging in mints a device
session too: the browser cookie then carries a device token, never the file
secret. The file secret itself is accepted from loopback only; any other peer
gets `pair_required`. A device session expires after `device_idle_days` in
`~/.hboard/daemon.yaml` (default 90) without activity.

In the app you file new items, approve gates and spec changes, release or
withdraw holds (reopening or withdrawing an item clears its hold), and see what needs you.
The `POST /v1/...` actions always answer JSON. `GET /v1/needs-you` lists approvals that
are older than `approval_reminder_hours` (default 24) first, oldest first, then
the newer ones, newest first. Holds stay in their previous order.

### 6. Operate the daemon

```sh
hboard --version        # version, commit hash and schema version, e.g. "hboard 0.1.0 (f415694, schema 7)"
hboard status           # one screen: version, uptime, per-project records per state, open approvals,
                        # active holds and leases, last sweeper run, db size, schema version
hboard status --json    # the same object as JSON; exit 0 when healthy, 2 when the daemon is unreachable
hboard doctor           # health checks: config validity, ui-secret and token-store permissions, listen
                        # address and tailnet advice, schema version, generated harness files vs roles.yaml,
                        # and a warning when the binary embeds the placeholder instead of the app;
                        # exit 0 when clean, non-zero with the list of fixes otherwise
hboard backup  --project default --out backup.db     # consistent copy of the project db (VACUUM INTO)
hboard restore --project default --from backup.db    # refuses to overwrite a db used by a running daemon,
                                                     # a newer schema or a corrupt file
hboard export  --project default --out export/ --since 1234
                        # NDJSON (events, records, steps, verdicts, approvals, facts, sessions, runs)
                        # plus manifest.json with hashes, row counts and schema version;
                        # drop --since for a full export
```

`status`, `backup`, `restore`, `doctor` and `export` are owner operations: they use
`~/.hboard/ui-secret` or the local daemon home, never a role token.

Schema upgrades are one-way. Before running a new binary on an existing database, take a
backup (`hboard backup --project default --out before-upgrade.db`).

A one-shot demo that does steps 1 to 3 in a throwaway directory: `bash scripts/demo.sh`
(or `fish scripts/demo.fish`). Check the shim before attaching a harness: `bash scripts/probe-shim.sh`.

### The app bundle under /app/

The daemon serves the Exact web app at `/app/`. The bundle is public so the app
can load before asking for a login. Owner data stays behind authentication.

### Build a binary with the UI

From the repository root, build the pinned UI before compiling HBoard.

```sh
bash app/scripts/setup.sh
bash app/scripts/build.sh
cargo build --release
```

`crates/hboard/build.rs` embeds `app/dist/` only if it contains an index.html
when Cargo builds the binary. Otherwise it embeds `app/placeholder/`.
`/` always redirects to `/app/`. A placeholder build serves a minimal page there that
says the app was not built.
On a running daemon, `hboard status --json` or `GET /v1/status` shows
`app.source` and the bundle hash. The built UI reports `dist`. For development,
`HBOARD_APP_DIR=<folder>` serves that folder on each request and reports `dir`.
The folder must contain an index.html. See the [app README](app/README.md).

## How work flows

A workflow is a YAML file. This is the shipped `coding-task`:

```yaml
name: coding-task
applies_to: task
flow:
  - step: builder.implement
    requires: [spec_rows_approved, tests_pass]
  - step: reviewer.verify
    on_reject: builder.implement
    max_loops: 3
    on_exhausted: human
```

```
queued -> leased -> verifying -> accepted
                        |
                        +-- reject --> queued   (loop count + 1)
                        +-- too many rejects --> held for a human   (on_exhausted)
leased -> needs_check   (lease expired or 40 minutes of silence)
```

Flow entries are `step`, `gate: human.approve`, `file` (create follow-up records) and `land`.
Steps, verification stages, loops, guards and `gate` and `file` entries run today. A `land` entry parks
the run as `awaiting_landing`; landing itself is still to come. The guards are a fixed list evaluated by code: `spec_rows_approved`, `tests_pass`,
`human.approve`, `verifier.accept`, `within_loop_limit`.

Honest note on `tests_pass`: the builder reports its own test result. The engine records and checks
that claim, but it is the independent verifier re-running the check that actually authorises acceptance.

The shim exposes 10 MCP tools by default: `join`, `claim_next`, `heartbeat`, `request_approval`,
`record_learning`, `read_item`, `list_items`, `add_fact`, `submit`, `verify`.
`HBOARD_EXPERIMENTAL=1` adds the landing tools.

## Configuration at a glance

| Where | What |
| --- | --- |
| `<repo>/.hboard/roles.yaml` | Roles, their tools, check command, `independent_of`, model families |
| `<repo>/.hboard/teams.yaml` | Which roles and workflows belong to a team |
| `<repo>/.hboard/workflows/*.yaml` | The flows |
| `<repo>/.hboard/skills/` | The instructions each role's session follows |
| `~/.hboard/daemon.yaml` | Listen address (loopback/tailnet only, else refused), `public_url`, `listen_all_interfaces`, projects, lease and inactivity limits |
| `HBOARD_TOKEN`, `HBOARD_URL` | Used by the shim: the role token and the daemon address |
| `HBOARD_PROJECT` | Project the shim talks to (sent as `X-HBoard-Project`) |
| `HBOARD_AUTOSTART=1` | `hboard mcp` starts the daemon itself when a loopback URL has no answer |
| `HBOARD_TRACE=<path>` | Log shim methods and protocol versions only (mode 0600, no arguments, no token) |
| `HBOARD_APP_DIR=<folder>` | Serve this folder under `/app/` instead of the embedded bundle (must contain `index.html`) |

A change to `.hboard/` takes effect when the daemon restarts, and runs already in flight keep the
workflow they started with.

## Developer guide

```sh
cargo build --workspace
cargo test --workspace          # run it a few times; tests are meant to be deterministic
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
bash scripts/verify.sh          # the full gate (tests + failpoint pass + lint + dependency rules + probes)
bash scripts/e2e.sh             # the E2E reality scenarios; slow tests run here with --include-ignored
bash app/scripts/ui-verify.sh   # the UI gate: type check, lint and unit tests of the app
bash app/scripts/e2e-ui.sh layout   # checks in a real Chrome (also: world, decisions, faults, live, sessions, ...)
```

`app/scripts/e2e-ui.sh` needs `HBOARD_BIN` (a binary built with the UI), `BUN` (the pinned Bun) and
`CHROME`, and the `sqlite3` command line tool. See [app/README.md](app/README.md).

The E2E runner reports temporary entries left by each test file in an isolated
temp directory. To measure inbox latency at 500 pending approvals, run
`HBOARD_E3_PENDING=500 cargo test -p hboard --test e2e_volume -- --ignored --nocapture`.
The default is 5,000 pending approvals.

### Layout

```
crates/
  hboard-core/     engine, domain types, the Store trait, config + validator, guards, leases, cron, clock
  hboard-sqlite/   the SQLite adapter (the only crate that uses rusqlite)
  hboard-mcp/      the stdio MCP shim and its tool table (also a standalone `hboard-mcp` binary)
  hboard/          the `hboard` binary: CLI, grants, daemon (HTTP API, pairing and login pages, embedded app)
app/               the web app (Exact framework), its scripts, tests and docs (`app/docs/`)
examples/hboard/   the files `hboard init` copies
docs/              architecture, conformance, decisions, known gaps, backlog, field test
scripts/           demo and shim probe, each in fish and bash
```

### Rules of the codebase

- `hboard-core` is synchronous and knows nothing about HTTP, MCP or SQLite.
- `hboard-mcp` depends on no other HBoard crate, and only `hboard-sqlite` depends on rusqlite.
  Check with `cargo tree -p hboard-mcp` and `cargo tree -i rusqlite`.
- Time comes from an injectable clock, and tests use a fake one. No test depends on wall-clock time,
  a fixed port or a fixed path.
- Fewer dependencies is better: every new one gets a line in `docs/DEPENDENCIES.md`.
- No `unwrap` or `expect` in non-test code (denied by lint).
- Every change updates the matching rows of `docs/CONFORMANCE.md` and `docs/TEST_MATRIX.md`.
- No GitHub CI: the checks above are run by hand before pushing.

### Adding a storage adapter

Implement `Store` from `hboard-core` and run the conformance suite exposed by the `testing` feature.
An adapter must pass it unchanged.

### Where to read next

| File | Why |
| --- | --- |
| `docs/ARCHITECTURE.md` | Processes, step lifecycle, guards, crate graph |
| `docs/CONFORMANCE.md` | What is covered, partial or experimental, by test name |
| `docs/DECISIONS.md` | Design choices and their reasons |
| `docs/KNOWN_GAPS.md` | Findings and open gaps |
| `docs/BACKLOG.md` | Planned work that is not started |
| `docs/ROADMAP.md` | Order of work, and the plans for settings, agents, project management and product documents |
| `docs/THREAT_MODEL.md` | What the daemon defends against, and what it does not |
| `app/README.md` | Building, serving and testing the web app |
| `docs/FIELD_TEST.md` | The checklist for the first real two-machine run |
| `docs/DOGFOOD.md` | Running HBoard's own work through HBoard |

## Working with agents

HBoard is itself built by coding agents (a Rust agent and a UI agent) that a reviewer checks.
The standing rules, also recorded in `docs/DECISIONS.md`:

- Verify claims independently: run `bash scripts/verify.sh` and probe a real daemon; do not
  trust a report.
- No GitHub CI. The Rust agent pushes to `main` after the gate passes. The UI agent pushes
  only its own `ui/<name>` branch, and a UI branch is merged to `main` on the owner's go.
- Never stop or kill a process you did not start, and keep tests hermetic: no fixed port, no
  fixed path, no dependence on a daemon already running on the machine.
- Back up the database before a schema migration; migrations do not go back.
- Every change updates `docs/CONFORMANCE.md` and `docs/TEST_MATRIX.md`; known gaps go to
  `docs/KNOWN_GAPS.md`, ideas to `docs/BACKLOG.md`.

See also `AGENTS.md` for the Rust quality gate.

## Security in one paragraph

Role tokens are stored hashed. Approvals need the web UI secret cookie, and role tokens are refused
there. The daemon binds to loopback by default and refuses any non-loopback, non-tailnet `listen`
before binding unless you set `listen_all_interfaces: true`; every UI and owner route also checks the
caller's real address and answers `403 source_not_allowed` outside loopback and the tailnet ranges
(`100.64.0.0/10`, `fd7a:115c:a1e0::/48`), and five failed logins from one address within a minute get
`429`. If the daemon is reached under a tailnet name, set `public_url` in `~/.hboard/daemon.yaml` so
the Origin check accepts that host (and the cookie gets `Secure` when it is `https`). Agent sessions
run commands with your rights, so HBoard coordinates agents and is **not a sandbox**; the permission
files it generates narrow what a harness will try, nothing more.

## Roadmap

Filing (the app and `hboard file`), hardening (crash tests, backup and restore, `hboard doctor`,
limits, export, token lifecycle) and the first features (M5 pins, `after` ordering, shared
resources with capacity) are built; see `docs/CONFORMANCE.md`. Next: the first real two-machine
field test (`docs/FIELD_TEST.md`), then questions up a chain, landing on the exact tree, live
notifications, capability tiers, workflow templates and stats. `docs/BACKLOG.md` holds the written
specifications (N3, N6, N7, N9, N13); the other items have no specification yet.

## Licence

No licence has been chosen yet. Until one is added, all rights are reserved.
