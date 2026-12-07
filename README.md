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

## Drive an OpenCode session

The [OpenCode owner guide](docs/OPENCODE_GETTING_STARTED.md) covers the
pinned installation, runner configuration, spend controls and first
supervised session. Install HBoard using the instructions below first.

## Install

### Prerequisites

- The pinned Rust toolchain, `git`, and a C compiler (SQLite is bundled).
- Bun **1.4.2** for the web app. Put it on `PATH`, install it at
  `$HOME/.bun-1.4.2/bin/bun`, or set `BUN` to the executable. Setup fails
  in a fresh home if it cannot find that version.
- Allow roughly 2.8 GB for `app/.exact` on a fresh install and more for
  build caches. A reference run took about 130 seconds to build the UI
  and 170 seconds for the full install; timings vary by machine.
  See the [app build guide](app/README.md) for details.

```sh
git clone https://github.com/Herklos/Board.git
cd Board
bash app/scripts/setup.sh      # the pinned UI toolchain
bash app/scripts/build.sh      # builds app/dist
cargo install --path crates/hboard --locked
hboard --version
```

`cargo install --path crates/hboard --locked` replaces the binary in the
default Cargo install root (`~/.cargo/bin/hboard` when using the default
Cargo home). If your daemon uses that path, stop it before installing, or
install side by side with `cargo install --path crates/hboard --locked --root <install-dir>`.

The order matters: the UI is embedded into the binary when Cargo builds it. Without
`app/dist/index.html` the binary embeds a placeholder page that says the app was not built;
`hboard doctor` and `hboard status` warn about it. See [The app bundle under /app/](#the-app-bundle-under-app).

A release archive is the other way in. `bash scripts/release.sh` (or `fish scripts/release.fish`) builds the UI first (`bash app/scripts/setup.sh`, then `bash app/scripts/build.sh`), then both release binaries. It stops if `app/dist/index.html` is missing or the binary still embeds the placeholder. The archive lands in `dist-release/` (gitignored). `bash scripts/install.sh` (or `fish scripts/install.fish`) checks SHA256SUMS, installs matching `hboard` and `hboard-runner` executables side by side in `~/.local/bin` unless you pass `--prefix`, and installs a user-level service for the daemon only. Uninstall removes both executables and leaves `~/.hboard`, including the runner configuration, untouched. Pass `--project-dir` for the service working directory. The scripts do not use sudo or the network. Publishing stays an owner action (`docs/RELEASE.md`).

fish and bash both work for everything below.

To rebuild an existing user-level install from this checkout, run
`bash scripts/rebuild.sh --dry-run` first. Use `--sandbox` for a disposable
rehearsal. See the [local rebuild runbook](docs/RELEASE.md#rebuild-a-local-install)
for replacement, backup retention, and rollback.

## Usage

### 1. Set up a project

```sh
cd your-repo
hboard init        # writes .hboard/ (roles, teams, workflows, skills) and ~/.hboard/daemon.yaml
hboard validate    # checks project and daemon configuration; exits non-zero on failure
```

Validation rejects unknown keys in project files such as the roles configuration. Run
`hboard validate` before any restart after an upgrade; see the
[configuration migration guide](docs/CONFIG_MIGRATION.md).

Failed commands report `<path>: <CODE>: <message> -> <next>` on stderr
and exit non-zero. A `-` means no path applies. Look up a code with, for example,
`hboard explain E-CLI-004`. See [the error format decision](docs/DECISIONS.md#dn-373--one-cli-error-line).

### 2. Start the daemon

```sh
hboard up           # start the daemon (or attach to the one that runs) and print its URL
hboard up --json    # print {"url","pid","started","version","stale"} only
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

`hboard up` and `hboard daemon --check` print each project they load: its name, its directory, and its role names. When `projects:` is empty, the line says the current directory is the project. Human `hboard up` prints that after the URL line. With `--json`, project lines, reachability, and warnings go to stderr, so stdout stays one JSON object.

`hboard up`, `hboard status`, and `hboard doctor` compare the running daemon's version and commit (`GET /v1/status`) with this binary. When they differ, one stderr line names both and says to run `hboard restart`. Exit codes of `hboard up` stay 0, 1, 2, and 3.
`hboard doctor` exits 0 when no check fails (warnings alone do not fail it), and 2 when any check fails.

One stderr line says whether other devices can reach the daemon (listen address and `public_url`). If `public_url` is not a loopback address but the daemon is bound to loopback only, or the running daemon is bound differently from `~/.hboard/daemon.yaml`, the warning names `hboard restart`. A configured port of 0 is not a bind mismatch.

`hboard restart` proves the listener is an hboard daemon owned by the current user, sends SIGTERM, waits for it to exit, then starts a daemon the way `hboard up` does. It prints one line. `hboard stop` uses the same proof. When nothing is listening, stop prints `hboard: no daemon is listening; stop is a no-op` and exits 0. If the process cannot be proved, both commands refuse and change nothing.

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

If `qrencode` is missing, stderr names `brew install qrencode` (macOS) and `apt install qrencode` (Debian or Ubuntu). The link on stdout is still the pairing link. It is valid for 5 minutes and works once.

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

After `hboard up`, one `enroll` per role writes the token, the harness MCP
wiring, role grants, and Stop and SessionStart hooks for the selected harness.
The default directory is `./.hboard/harness/`. Existing custom hooks are kept.
`--all` enrolls every role in the project's roles file, one token each.

```sh
hboard enroll builder --machine laptop-a --harness claude-code
hboard enroll reviewer --machine laptop-b --harness codex
hboard enroll --all --machine laptop --harness claude-code
```

Enroll writes `~/.hboard/env/<role>.env` as shell-neutral `KEY=value`
assignments (file mode 600, directory mode 700). Copy the loader line printed
by enroll to export those assignments in your shell; do not `source` the file.
The loader uses fish when `$SHELL` is fish and otherwise works in bash and zsh.
Use `--shell bash`, `--shell zsh`, or `--shell fish` to override detection.

For harnesses, enroll prints a separate launch command. Alternatively,
`hboard launch` reads the private file and passes the environment to the child
without changing your shell. For Codex, review the new or changed commands
with `/hooks` before the loop runs.

Enroll never prints the token or writes it to harness settings. `--env-file
agent.env` also writes the neutral assignments to that path with mode 600.
`--json` returns `env_file` instead of `token`, and no launch command.
`--env-file` does not combine with `--all`. Enrolling a role and machine that
already has a token exits 4 with a `--rotate` hint. With `--rotate` the old
token is replaced and refused on its next call. With no daemon, `enroll`
exits 2 and says `start it with: hboard up`.

```sh
hboard launch builder --harness claude-code
hboard launch reviewer --harness codex
```

`hboard launch` reads the mode 600 env file, sets the variables on the child
only, and execs the harness. The token is not an argument. Launch looks in
`./.hboard/harness/`, not in a custom enroll `--dir`.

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

A `coding-task` claims only after each cited spec row is approved. File the
row, approve it in the web UI, then file the task with `--cited`.

```sh
hboard file --kind spec_row --title 'Ping response' --criterion '[test] GET /ping returns 200' --workflow spec-change
# Approve that spec row in the web UI (the open: URL printed above).
hboard file --kind task --title 'Ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task --cited '<spec-row record id>'
```

After joining, call the MCP tool [`claim_next`](docs/MCP_REFERENCE.md) to
lease eligible work. When nothing is claimable it returns
`{"step_id": null, "reason": ...}`.
`reason` is `blocked_by:<clause>` (for example `blocked_by:spec_rows_approved`),
`no_team_match`, `awaiting_human_gate`, or `no_work`. It describes only the
caller's eligible scope. A resource at capacity can instead return an error.

This posts to the daemon's `POST /v1/records` with the UI secret from
`~/.hboard/ui-secret` (role tokens are refused on that endpoint). The same
action is the new-item form in the app after logging in. `--url` or
`HBOARD_URL` selects a non-default daemon. When no daemon answers, `file`
exits 2 and prints `start it with: hboard up`, like the other daemon-needing
subcommands (`status`, `pair`, `devices`, `enroll`).

The generated files are a hint to the harness, not an OS sandbox. See Choosing harnesses.

### 4. Open the sessions

```sh
hboard launch builder --harness claude-code
hboard launch reviewer --harness codex
```

Each session follows the role's skill in `.hboard/skills/` (`plan`, `build`, `verify`).

### Choosing harnesses

A harness is a property of the session, not of the role. Any role can run on Claude Code or on Codex.

Pairing A, builder on Claude Code and reviewer on Codex:

```sh
hboard enroll builder --machine laptop-a --harness claude-code
hboard enroll reviewer --machine laptop-b --harness codex
hboard launch builder --harness claude-code
hboard launch reviewer --harness codex
```

Pairing B, builder on Codex and reviewer on Claude Code:

```sh
hboard enroll builder --machine laptop-a --harness codex
hboard enroll reviewer --machine laptop-b --harness claude-code
hboard launch builder --harness codex
hboard launch reviewer --harness claude-code
```

Independence uses the model family in the project's roles file (`claude` is anthropic, `gpt` and `codex` are openai). Builder on one family and reviewer on the other is accepted. Both on the same family is refused when the reviewer verifies (`same_family`). Claiming the verifying step can still succeed. The refusal is on verify.

Claude Code evaluates deny, then ask, then allow (checked 2026-12-02, see DN-51). A builder allow of `Edit(.hboard/worktrees/builder/**)` pre-approves that glob. Other edits still prompt. A reviewer `deny` of `Edit` blocks edits in the permission dialog. The file does not set `sandbox.enabled`.

Codex `sandbox_mode` is `workspace-write` for a role with `write`, and `read-only` otherwise. `workspace-write` makes the whole working directory writable. `writable_roots` only adds directories, so the worktree glob is not a write limit. Codex has no allow-list for the role check command. The generated file says so.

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
hboard --version        # version, commit hash and schema version, e.g. "hboard 0.1.0 (f415694, schema 12)"
hboard status           # one screen: version, uptime, per-project records per state, open approvals,
                        # active holds and leases, last sweeper run, db size, schema version
hboard status --json    # the same object as JSON; exit 0 when healthy, 2 when the daemon is unreachable
hboard doctor           # health checks: config validity, ui-secret and token-store permissions, listen
                        # address and tailnet advice, schema version, generated harness files vs roles.yaml,
                        # and a warning when the binary embeds the placeholder instead of the app;
                        # exit 0 when clean, non-zero with the list of fixes otherwise
hboard restart          # restart through the user service manager when supervised, otherwise like hboard up
hboard stop             # stop a proved hboard daemon; no-op (exit 0) when nothing is listening
hboard backup  --project default --out backup.db     # consistent copy of the project db (VACUUM INTO)
hboard backup  --all --out backup-set/              # snapshot all configured stores without migrating
hboard restore --project default --from backup.db    # refuses to overwrite a db used by a running daemon,
                                                     # a newer schema or a corrupt file
hboard export  --project default --out export/ --since 1234
                        # NDJSON (events, records, steps, verdicts, approvals, facts, sessions, runs)
                        # plus manifest.json with hashes, row counts and schema version;
                        # drop --since for a full export
```

`status`, `backup`, `restore`, `doctor` and `export` are owner operations: they use
`~/.hboard/ui-secret` or the local daemon home, never a role token.

Export verifier rejections and owner declines from projects that define the domain.
When multiple projects define it, the export includes each project's records in
project-name order. If no configured project defines the domain, the command
reports an error and exits with a non-zero status.

```sh
hboard export evals --domain ops --since 2026-01-01 --include-papercuts
```

Redirect stdout with `> evals.ndjson` to save the JSON lines to a file.
`--since` includes decisions and reports from midnight UTC on that date. Omit
`--include-papercuts` to export rejections only. If the domain has no matching
examples, the file is empty and the command reports that on stderr.

Schema upgrades are one-way. Before running a new binary on an existing database, take a
backup (`hboard backup --project default --out before-upgrade.db`).

A one-shot demo that does steps 1 to 3 in a throwaway directory: `bash scripts/demo.sh`
(or `fish scripts/demo.fish`). Stop it with `hboard demo stop --home <demo-home>`,
using the isolated home printed by the script. Check the shim before attaching
a harness: `bash scripts/probe-shim.sh`.

After a stopped runner has exited, `hboard runner resume` clears its persistent
stop marker without launching anything. It is safe to repeat. Start the
configured runner explicitly with `hboard runner run`. See the
[runner recovery decision](docs/DECISIONS.md#dn-374--runner-stop-diagnostics-and-submit-permissions).

When you start an agent and it connects through the MCP shim, it uses `attach`,
the only built-in session adapter. The [session adapters plan](docs/plans/11-session-adapters.md)
describes possible future adapters.

### The app bundle under /app/

The daemon serves the Exact web app at `/app/`. The bundle is public so the app
can load before asking for a login. Owner data stays behind authentication.

### Build a binary with the UI

From the repository root, build the pinned UI before compiling HBoard.

For an existing local install, start with `bash scripts/rebuild.sh --dry-run`
or rehearse with `bash scripts/rebuild.sh --sandbox`. See the
[rebuild runbook](docs/RELEASE.md#rebuild-a-local-install) for replacement
and rollback.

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
`HBOARD_EXPERIMENTAL=1` adds `ask`, `answer_question`, `pass_up`, and the landing tools.
`ask` is granted to every role. `answer_question` and `pass_up` are granted only when a role's tools list contains `coordinate`. The shipped examples do not list it. The inbox shape is `docs/N3_UI_CONTRACT.md`.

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

`hboard init` writes the [shipped block-format roles](examples/hboard/roles.yaml).
For example, a planner can declare its tools and record access like this:

```yaml
roles:
  planner:
    class: manager
    skill: plan
    tools: [read, spec]
    reads: [spec_row, roadmap_phase, task, decision]
    writes: [spec_row, roadmap_phase, decision]
    check: "hboard validate"
```

Run `hboard validate` before restarting after a configuration change or upgrade.
See the [configuration migration notes](docs/CONFIG_MIGRATION.md) for unknown keys.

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
temp directory. The default volume run measures inbox latency at 5,000 pending
approvals and keeps the debug p95 budget at 200 ms. Each approval `created_at`
is parsed once (DN-91). To measure 500 pending approvals, run
`HBOARD_E3_PENDING=500 cargo test -p hboard --test e2e_volume -- --ignored --nocapture`.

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

See the [public documentation index](docs/README.md) for a suggested reading order.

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
files it generates narrow what a harness will try, nothing more. Claude Code permissions are a
dialog, not an OS boundary. Codex `workspace-write` can write the whole working directory.
`hboard enroll` writes the role token to `~/.hboard/env/<role>.env` (mode 600) for `hboard launch`.
That store is proposed in DN-50 and is not an accepted control. Any same-user process can read it.
The token is not placed in the harness files, in argv, in logs, or in the process argument list.

## Roadmap

Filing (the app and `hboard file`), hardening (crash tests, backup and restore, `hboard doctor`,
limits, export, token lifecycle) and the first features (M5 pins, `after` ordering, shared
resources with capacity) are built; see `docs/CONFORMANCE.md`. Next: the first real two-machine
field test (`docs/FIELD_TEST.md`), then questions up a chain, landing on the exact tree, live
notifications, capability tiers, workflow templates and stats. `docs/BACKLOG.md` holds the written
specifications (N3, N6, N7, N9, N13); the other items have no specification yet.

## Licence

No licence has been chosen yet. Until one is added, all rights are reserved.
