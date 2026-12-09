<p align="center">
  <img src="docs/assets/logo.svg" alt="HBoard logo" width="96" height="96">
</p>

<h1 align="center">HBoard</h1>

<p align="center">
  <strong>Your agents pull the work. A different model checks it. You approve.</strong>
</p>

<p align="center">
  <a href="https://github.com/Herklos/Board/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Herklos/Board?sort=semver"></a>
  <a href="LICENSE"><img alt="Licence: MIT" src="https://img.shields.io/github/license/Herklos/Board"></a>
</p>

<p align="center">
  A pull-based work hub for AI coding agents.<br>
  One binary · SQLite · MCP over stdio · workflows are YAML, enforced by code · self-hosted
</p>

## Why HBoard

- **Pull, not push.** You already run agent sessions on several machines; HBoard is what they report to. A session joins, calls `claim_next`, works, and calls `submit`. Nothing is pushed into a session you did not open. The daemon does not start agent sessions and holds no provider credentials. An optional owner-local runner can launch configured sessions; agents still join and pull work over MCP.
- **An independent verifier.** A different model family checks the work. The builder cannot verify itself, and one model family cannot sign off on the same family.
- **You approve, agents cannot.** Approvals live in the web UI behind a secret cookie.
- **Workflows are data, built for restarts.** Roles, flows, loops, and guards live in `.hboard/*.yaml`, and each run stays pinned to the workflow snapshot it started with. One writer (the daemon) commits every move in one SQLite transaction, with idempotency keys, leases, and a sweeper.

```sh
curl -fsSL https://raw.githubusercontent.com/Herklos/Board/main/install.sh | bash
cd your-repo
hboard init --domain code --param check="cargo test"
hboard up
```

Open the URL `hboard up` prints and log in with `~/.hboard/ui-secret`. The full walkthrough is in the [Quickstart](#quickstart-60-seconds).

## Install

Release archives are available for macOS (arm64 and x86_64) and Linux (x86_64 and aarch64). The Linux archives are built on Ubuntu 22.04 and require glibc 2.34 or later (built and smoke-tested on glibc 2.35) and OpenSSL 3 (`libssl.so.3`). Ubuntu 20.04 and Debian 11 do not meet those requirements.

The OpenCode runner adapter inspects processes with `ps` and `lsof`. Both must be installed for its crash recovery to work; without `lsof` recovery refuses to run rather than guess.

```sh
curl -fsSL https://raw.githubusercontent.com/Herklos/Board/main/install.sh | bash
```

This installs `hboard` and `hboard-runner` from the latest release to `~/.local/bin` by default, without sudo. Add that directory to `PATH` if prompted. For options, use `bash -s -- <command>` after the pipe followed by any options. For example, to update:

```sh
curl -fsSL https://raw.githubusercontent.com/Herklos/Board/main/install.sh | bash -s -- update
```

| Command or option | Behavior |
| --- | --- |
| `update` | Installs the selected release and keeps the previous executable pair when one is installed. If an installed pair and `~/.hboard/daemon.yaml` exist, the installer backs up all project databases under `~/.hboard/backups` before replacing the binaries, unless you pass `--no-backup`. Use `--version VERSION` to select a release. |
| `rollback` | Reinstalls the previous executable pair from the local `.prev` files. Databases stay at their current schema. A schema migration may require restoring a backup separately. |
| `install --service --project-dir DIR` | Configures a per-user daemon service with an existing project directory as its working directory. The same options work with `update`. The installer restarts a detected active service when replacing the binaries and prompts you to restart a detected manual daemon. |
| `install --verify-attestation` | Requires `gh` and verifies the archive with `gh attestation verify` for `Herklos/Board` before unpacking it. Verification failure stops the install. This option also works with `update`. |
| `uninstall` | Removes the user service definition and its `.bak*` copies, the two executables and their `.prev` copies, and the installation manifest at `${XDG_DATA_HOME:-$HOME/.local/share}/hboard/install.manifest`. Keeps `~/.hboard`. |
| `uninstall --purge` | Also removes `~/.hboard` (including local databases, configuration, tokens, and backups) and files matching `hboard-*.config.toml` in the Codex configuration directory (`$CODEX_HOME` or `~/.codex`). Use `--dry-run` to preview the paths. Type `purge` at the confirmation prompt or pass `--yes` for noninteractive use. |
| `uninstall --purge --keep-backups` | Preserves `~/.hboard/backups` and removes the remaining contents of `~/.hboard`, including hidden entries. |

The purge does not target project repositories' `.hboard/` directories (including their harness files), the configured backup target outside the daemon home, `hooks.json`, or `~/.cargo/bin/hboard`. Keep the backup target outside `~/.hboard` so it is outside the directory being purged. Purge refuses a configured project inside the daemon home. If the daemon still answers after service removal, uninstall stops before deleting files.

HBoard releases have no Apple distribution signature or notarization. A download via `curl` does not add the macOS quarantine attribute, and the installer tries to clear it on both binaries. If you download the archive in a browser and unpack it manually, use `xattr -d com.apple.quarantine` on each extracted executable if it has that attribute.

The installer checks the archive against the published `SHA256SUMS`, then checks the files against the archive's own checksum list. These checks detect corruption but do not protect against a compromised repository that can replace both the files and the checksums. Provenance attestations verified by `gh attestation verify` identify which workflow built the archive.

**Licence.** HBoard is distributed under the [MIT licence](LICENSE). See the [third-party notices](THIRD_PARTY_NOTICES.md) for bundled components.

## Quickstart (60 seconds)

If you installed a release above, skip the source build and start in your project directory.

Prerequisites: the pinned Rust toolchain, `git`, a C compiler (SQLite is bundled), and Bun **1.4.2** on `PATH`, at `$HOME/.bun-1.4.2/bin/bun`, or in `BUN`. Details: [`app/docs/UI.md`](app/docs/UI.md).

The UI is embedded when Cargo builds the binary. Build it first. Without `app/dist/index.html` the binary embeds a placeholder that says the app was not built. `hboard doctor` and `hboard status` warn about that.

```sh
git clone https://github.com/Herklos/Board.git
cd Board
bash app/scripts/setup.sh
bash app/scripts/build.sh
cargo install --path crates/hboard --locked
hboard --version
```

`cargo install --path crates/hboard --locked` replaces `~/.cargo/bin/hboard` when that is the Cargo home. Stop a daemon that uses that path first, or install beside it with `--root <install-dir>`.

```sh
cd your-repo
hboard init --domain code --param check="cargo test"
hboard validate
hboard up
```

`hboard init --domain code` does not prompt. It fails unless `check` is passed with `--param check=COMMAND`, or the project has a `Cargo.toml`, `package.json`, `pyproject.toml`, or `go.mod` that supplies `cargo test`, `npm test`, `pytest`, or `go test ./...`.

Open the URL `hboard up` prints (`/` redirects to `/app/`), or set `HBOARD_URL` to that address. `hboard init`, and `hboard up` when `~/.hboard/daemon.yaml` is missing, write a free loopback port into that file. Log in with `~/.hboard/ui-secret`.

File a spec row. Shipped `spec-change` is team `product`: `planner.draft_spec`, then `reviewer.critique`, then `gate: human.approve`. Enroll `planner` and `reviewer` on different model families and launch them. `join` uses team `product`. The approval then appears in the web UI. Independence is the family in the project's roles file (`claude` is anthropic; `gpt` and `codex` are openai). The same family is refused when the reviewer verifies (`same_family`).

```sh
hboard file --kind spec_row --title 'Ping response' --criterion '[test] GET /ping returns 200' --workflow spec-change
hboard enroll planner --machine laptop-a --harness claude-code
hboard enroll reviewer --machine laptop-b --harness codex
hboard launch planner --harness claude-code
hboard launch reviewer --harness codex
```

The planner follows `.hboard/skills/plan`. The reviewer follows `.hboard/skills/verify`.

Only after that approval can a `coding-task` that cites the row be claimed. That workflow is team `implementation` (`builder`, then `reviewer`). Enroll `builder` and launch it with the reviewer already enrolled. A second `enroll` of that reviewer and machine exits 4. `join` uses team `implementation`. The builder follows `.hboard/skills/build`.

```sh
hboard file --kind task --title 'Ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task --cited '<spec-row record id>'
hboard enroll builder --machine laptop-a --harness claude-code
hboard launch builder --harness claude-code
hboard launch reviewer --harness codex
```

A throwaway of init through filing: `bash scripts/demo.sh` (or `fish scripts/demo.fish`). Stop it with the isolated home the script prints:

```sh
hboard demo stop --home <demo-home>
```

Check the shim before attaching a harness: `bash scripts/probe-shim.sh`.

## How it works

```mermaid
flowchart LR
  session[Harness session] --> shim["stdio MCP shim"]
  shim --> daemon[Daemon]
  daemon --> engine[Engine]
  daemon --> sweeper[Sweeper]
  daemon --> db[SQLite]
  daemon --> api[HTTP API and web UI]
  browser[Browser or phone] --> api
  runner[Optional owner-local runner] -.-> daemon
```

The harness starts `hboard mcp`. The shim speaks MCP on stdio and HTTP plus a role token to the daemon. The daemon runs the engine and the sweeper, stores state in SQLite, and serves the API and the web UI. An optional owner-local runner (`hboard-runner`) drives configured sessions on the same machine. See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

Step lifecycle:

```
queued -> leased -> verifying -> accepted
                        |
                        +-- reject --> queued
                        +-- too many rejects --> held for a human
leased -> needs_check
```

A reject returns the step to `queued` and increments the loop count. Exhausting `max_loops` applies `on_exhausted`: `human` holds the run for a person; `fail` fails it. A lease that expires, or 40 minutes of silence (`inactivity_minutes`, default 40), moves the step to `needs_check`.

Shipped `coding-task` ([`examples/hboard/workflows/coding-task.yaml`](examples/hboard/workflows/coding-task.yaml)):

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

Flow entries are `step`, `gate: human.approve`, `file` (follow-up records), and `land`. Steps, verification, loops, guards, and `gate` and `file` run today. A `land` entry parks the run as `awaiting_landing`.

Guards are a fixed list evaluated by code: `spec_rows_approved`, `tests_pass`, `human.approve`, `verifier.accept`, `within_loop_limit`, `links_resolve`, `no_dependency_cycle`, `dates_ordered`, `epic_has_acceptance`, `release_content_done`, `schema_valid`, `references_resolve`, `tokens_valid`, `contrast_ok`, `no_orphan_tokens`.

`tests_pass` records the builder's own test claim. Acceptance still depends on the independent verifier re-running the check.

`join` takes `model_family` and `team`. `team` is a name in [`examples/hboard/teams.yaml`](examples/hboard/teams.yaml) whose `roles` list includes this role (`product` lists `planner` and `reviewer`; `implementation` lists `builder` and `reviewer`). Pass `model_family` when the model is not already in the families list. After `join`, [`claim_next`](docs/MCP_REFERENCE.md) leases eligible work for that role and team. A queued step for the same role on another team yields `no_team_match`. An empty claim is `{"step_id": null, "reason": ...}` with `blocked_by:<clause>` (for example `blocked_by:spec_rows_approved`), `no_team_match`, `awaiting_human_gate`, or `no_work`, only inside the caller's scope. A resource at capacity can return an error instead.

## Usage

### Set up a project

```sh
hboard init
hboard validate
```

`hboard init` writes a minimal `.hboard/` (no roles and no domain catalogue) and `~/.hboard/daemon.yaml`, without overwriting. `hboard init --domain code` activates the code template and its recommended roles in that project only. Add another template with `hboard domain add`. A project may activate one domain, several, or none. `hboard validate` checks the project and the daemon configuration and exits non-zero on failure. Unknown keys in project files are rejected. Run it before a restart after an upgrade ([`docs/CONFIG_MIGRATION.md`](docs/CONFIG_MIGRATION.md)). See [`docs/DOMAIN_TEMPLATES.md`](docs/DOMAIN_TEMPLATES.md).

A change under `.hboard/` applies when the daemon restarts. Runs already in flight keep the workflow they started with.

### Start, stop, restart

```sh
hboard up
hboard up --json
hboard up --foreground
hboard daemon
hboard daemon --check
hboard restart
hboard stop
```

`hboard up` creates anything missing, probes the resolved URL, then attaches (`started: false`) or spawns `hboard daemon` in its own process group. Logs append to `~/.hboard/daemon.log` (mode 600). Exit codes: `0` started or attached, `1` the daemon died at start (a log tail is printed), `3` the address answers but is not this daemon, `2` a command that needs a daemon found none. After binding, the daemon writes `~/.hboard/daemon.addr` (mode 600, removed on graceful exit).

`hboard up` and `hboard daemon --check` print each loaded project: name, directory, and role names. An empty `projects:` list means the current directory is the project. One stderr line from `hboard up` says whether other devices can reach the daemon. With `--json`, project lines, reachability, and warnings go to stderr so stdout stays one JSON object (`url`, `pid`, `started`, `version`, `stale`).

`hboard up`, `hboard status`, and `hboard doctor` compare the running daemon's version and commit (`GET /v1/status`) with this binary. A mismatch is one stderr line that names both and says to run `hboard restart`. Exit codes of `hboard up` stay 0, 1, 2, and 3.

`hboard restart` proves the listener is an hboard daemon owned by the current user, sends SIGTERM, waits, then starts the way `hboard up` does. `hboard stop` uses the same proof. When nothing is listening, stop prints `hboard: no daemon is listening; stop is a no-op` and exits 0. If the process cannot be proved, both refuse and change nothing. Under a user service manager, `hboard restart` restarts through that manager.

`--foreground` runs the daemon in this process (service managers, terminal logs). `hboard daemon --check` validates the config, builds the engine, and exits.

### Roles, tokens, and harnesses

A harness is a property of the session, not of the role. Any role can run on Claude Code or on Codex.

```sh
hboard token create --role builder --machine laptop-a
hboard token create --role reviewer --machine laptop-b
hboard grants builder --harness claude-code --out builder.settings.json
hboard grants reviewer --harness codex --out reviewer.toml
hboard mcp-config --harness claude-code
hboard mcp-config --harness codex
hboard enroll builder --machine laptop-a --harness claude-code
hboard enroll reviewer --machine laptop-b --harness codex
hboard enroll --all --machine laptop --harness claude-code
hboard launch builder --harness claude-code
hboard launch reviewer --harness codex
```

The token from `hboard token create` is shown once. After `hboard up`, `enroll` writes the token, the harness MCP wiring, role grants, and Stop and SessionStart hooks. The default directory is `./.hboard/harness/`. Existing custom hooks are kept. `--all` enrolls every role in the roles file, one token each.

Enroll writes `~/.hboard/env/<role>.env` as shell-neutral `KEY=value` lines (file mode 600, directory mode 700). Copy the loader line enroll prints. Do not `source` the file. The loader uses fish when `$SHELL` is fish, otherwise bash and zsh. Override with `--shell bash`, `--shell zsh`, or `--shell fish`.

Enroll also prints a launch command. `hboard launch` reads the private file and execs the harness with those variables on the child only. The token is not an argument and is not printed. Launch looks in `./.hboard/harness/`, not in a custom enroll `--dir`. For Codex, review new or changed commands with `/hooks` before the loop runs.

`--env-file agent.env` writes the same assignments to that path (mode 600). `--json` returns `env_file` instead of a token, and no launch command. `--env-file` does not combine with `--all`. Enrolling a role and machine that already has a token exits 4 and hints `--rotate`. With `--rotate` the old token is replaced and refused on its next call. With no daemon, enroll exits 2 and says `start it with: hboard up`.

`hboard token create`, `revoke`, `list`, and `rotate` call the daemon's owner routes when one answers (`POST /v1/owner/tokens`, `GET /v1/owner/tokens`, `POST /v1/owner/tokens/revoke`, `POST /v1/owner/tokens/rotate`). A role token on those routes gets `wrong_credential`. With no daemon, or with `--direct`, they use the database and emit one `{"event":"direct_db"}` line on stderr. `hboard token list` prints one line per active token: `id`, `role`, `machine`, `project`, `last_seen`. Revoked rows are omitted. The owner API JSON from `GET /v1/owner/tokens` also includes `created` and `revoked`. Never a token, never a hash.

With `HBOARD_AUTOSTART=1`, `hboard mcp` starts the daemon when nothing answers at a loopback `HBOARD_URL` (`127.0.0.1`, `::1`, or `localhost`) and `~/.hboard/daemon.yaml` exists. One stderr line: `hboard: started daemon at <url>`. Stdout stays MCP.

The other pairing (builder on Codex, reviewer on Claude Code):

```sh
hboard enroll builder --machine laptop-a --harness codex
hboard enroll reviewer --machine laptop-b --harness claude-code
hboard launch builder --harness codex
hboard launch reviewer --harness claude-code
```

Generated files are a hint to the harness, not an OS sandbox. Claude Code evaluates deny, then ask, then allow. A builder allow of `Edit(.hboard/worktrees/builder/**)` pre-approves that glob. Other edits still prompt. A reviewer `deny` of `Edit` blocks edits in the permission dialog. The file does not set `sandbox.enabled`. Codex `sandbox_mode` is `workspace-write` for a role with `write`, and `read-only` otherwise. `workspace-write` makes the whole working directory writable. `writable_roots` only adds directories. Codex has no allow-list for the role check command. The generated file says so.

Claiming the verifying step can succeed when both roles share a family. The refusal (`same_family`) is on verify.

### File work

A `coding-task` claims only after each cited spec row is approved. File the row, let `spec-change` run `planner.draft_spec` and `reviewer.critique`, approve the gate in the web UI, then file the task with `--cited` (see the quickstart). `hboard file` posts to `POST /v1/records` with the UI secret from `~/.hboard/ui-secret`. Role tokens are refused there. The same action is the new-item form in the app. `--url` or `HBOARD_URL` selects a daemon. When none answers, `file` exits 2 and prints `start it with: hboard up`, like `pair`, `devices`, and `enroll`.

### Browser and phone

On the same machine, the secret in `~/.hboard/ui-secret` logs you in. From another device, pair first.

```sh
hboard pair
hboard pair --label phone --no-qr
hboard devices list
hboard devices revoke dev-1a2b3c4d
```

Host `~/.hboard/daemon.yaml` for a phone on the same tailnet:

```yaml
listen: 0.0.0.0:<port>
listen_all_interfaces: true
public_url: http://<tailnet-address-of-the-host>:<port>
```

Then `hboard up` (prints `public_url`) and `hboard pair` on the host. The link is valid for 5 minutes and works once. If `qrencode` is missing, stderr names `brew install qrencode` (macOS) and `apt install qrencode` (Debian or Ubuntu). The link on stdout is still the pairing link.

At `public_url`, `/` opens `/app/`. On a wildcard listen, the daemon also accepts UI posts from `127.0.0.1`, `localhost`, and `[::1]` on the same port. Every non-loopback, non-tailnet peer gets `source_not_allowed` (403). Every cross-site POST gets `foreign_origin`.

A pairing code's SHA-256 is stored in `~/.hboard/devices.db` (mode 600). Opening the link redirects to `/pair` and keeps the code in a short-lived cookie for that page. The confirmation form posts the code and the cookie is removed. A link with no code answers 400. A used, expired, or unknown code answers 403. Both show a notice with a link back to `/app/`. Logging in mints a device session too: the browser cookie then carries a device token, never the file secret. The file secret is accepted from loopback only. Any other peer gets `pair_required`. A device session expires after `device_idle_days` (default 90) without activity.

In the app you file items, approve gates and spec changes, release or withdraw holds (reopening or withdrawing an item clears its hold), and see what needs you. `POST /v1/...` actions answer JSON. `GET /v1/needs-you` lists approvals older than `approval_reminder_hours` (default 24) first, oldest first, then newer ones, newest first. Holds stay in their previous order.

### Operate

```sh
hboard --version
hboard status
hboard status --json
hboard doctor
hboard backup --project default --out backup.db
hboard backup --all --out backup-set/
hboard restore --project default --from backup.db
hboard mirror status
hboard export --project default --out export/ --since 1234
hboard export evals --domain ops --since 2026-01-01 --include-papercuts
hboard explain E-CLI-004
```

`hboard --version` prints `<name> <semver> (<short git sha>[-dirty], schema 21)`.

`hboard status` is one screen: version, uptime, records per state, open approvals, active holds and leases, last sweeper run, database size, schema version. `--json` is the same object. Exit 0 when healthy, 2 when the daemon is unreachable.

`hboard doctor` checks config, `ui-secret` and token-store permissions, listen address and tailnet advice, schema version, generated harness files against the roles file, and a placeholder bundle. Exit 0 when no check fails. Warnings alone do not fail it. Exit 2 when any check fails. If `public_url` is not loopback but the daemon is bound to loopback only, or the running bind differs from `~/.hboard/daemon.yaml`, the warning names `hboard restart`. A configured port of 0 is not a bind mismatch.

`status`, `backup`, `restore`, `doctor`, and `export` are owner operations. They use `~/.hboard/ui-secret` or the local daemon home, never a role token.

`hboard backup` is a consistent copy (`VACUUM INTO`). `--all` snapshots every configured store without migrating. `hboard restore` refuses a database a running daemon holds, a newer schema, or a corrupt file. Schema upgrades are one-way. Before a new binary touches an existing database:

```sh
hboard backup --project default --out before-upgrade.db
```

`hboard mirror status` prints each backup target. `hboard mirror run` snapshots now. `hboard mirror verify` restores the newest set into a temporary directory and checks it.

`hboard export` writes NDJSON (events, records, steps, verdicts, approvals, facts, sessions, runs) plus `manifest.json` with hashes, row counts, and schema version. Drop `--since` for a full export. `hboard export evals` writes verifier rejections and owner declines for projects that define the domain, in project-name order, as JSON lines on stdout. Redirect with `> evals.ndjson`. `--since` is midnight UTC on that date. Omit `--include-papercuts` for rejections only. If no configured project defines the domain, the command errors. If the domain has no matching examples, stdout is empty and stderr says so.

## Advanced

### Configuration

| Where | What |
| --- | --- |
| `<repo>/.hboard/roles.yaml` | Roles, tools, check command, `independent_of`, model families |
| `<repo>/.hboard/teams.yaml` | Roles and workflows on a team |
| `<repo>/.hboard/workflows/*.yaml` | Flows |
| `<repo>/.hboard/skills/` | Instructions each session follows |
| `~/.hboard/daemon.yaml` | Bind address, projects, leases, limits, backup mirror |
| `~/.hboard/runner.yaml` | Owner-local runner (`hboard-runner`) |
| `~/.hboard/ui-secret` | Web UI login secret (loopback) |
| `~/.hboard/tokens.db` | Hashed role tokens |
| `~/.hboard/devices.db` | Paired devices |
| `~/.hboard/env/<role>.env` | Mode 600 env for `hboard launch` |

`hboard init --domain code` writes the code template's roles from the embedded catalogue (the same text as [`examples/hboard/roles.yaml`](examples/hboard/roles.yaml) for those roles). A planner in that shape:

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

`~/.hboard/daemon.yaml` keys (unknown keys are refused):

| Key | Default | Meaning |
| --- | --- | --- |
| `listen` | `127.0.0.1:7878` | `host:port` |
| `projects` | empty | Hosted projects. Empty means the current directory |
| `roles_library` | unset | Shared roles directory |
| `lease_build_minutes` | 120 | Builder lease |
| `lease_review_minutes` | 30 | Other leases |
| `inactivity_minutes` | 40 | Silence before `needs_check` |
| `max_leased_per_harness` | 2 | Leases one harness may hold |
| `approval_reminder_hours` | 24 | Age before a reminder |
| `token_store` | `~/.hboard/tokens.db` | Token database |
| `limits` | see code | Rate and size limits |
| `shutdown_grace_seconds` | 10 | Drain on SIGTERM or SIGINT |
| `public_url` | unset | `http` or `https` origin, host only |
| `listen_all_interfaces` | false | Allow `0.0.0.0` or `::` |
| `device_idle_days` | 90 | Idle device session lifetime. Must be >= 1 |
| `sweep_interval_secs` | 60 | Sweeper period |
| `adapters` | empty | Named content adapters; sqlite is used when omitted |
| `backup` | empty targets | Scheduled backup mirror |

| Variable | Use |
| --- | --- |
| `HBOARD_TOKEN` | Role token for the shim |
| `HBOARD_URL` | Daemon base URL |
| `HBOARD_PROJECT` | Project the shim talks to (`X-HBoard-Project`) |
| `HBOARD_AUTOSTART=1` | Shim starts a daemon for an unanswered loopback URL |
| `HBOARD_TRACE=<path>` | Shim method and protocol log only (mode 0600; no arguments, no token) |
| `HBOARD_APP_DIR=<folder>` | Serve this folder at `/app/` (must contain `index.html`) |
| `HBOARD_EXPERIMENTAL=1` | List experimental MCP tools |
| `HBOARD_FAILPOINT=<name>` | Crash-test injection. Present only in a binary built with `--features failpoints` |

### Validate, error lines, explain

Failed commands print one stderr line:

```text
<path>: <CODE>: <message> -> <next>
```

A `-` means no path applies. Families: `E-CFG` (configuration), `E-CLI` (the command line and local files), `E-MCP` (shim credential file), `E-RUN` (daemon bind and the owner-local runner). The full table is [`docs/CONFIG_ERRORS.md`](docs/CONFIG_ERRORS.md). Look one code up with `hboard explain` (the embedded reference; the argument is a code such as `E-CFG-043` or `E-RUN-007`). The format decision is [DN-373](docs/DECISIONS.md#dn-373--one-cli-error-line).

### URLs, ports, reachability

Commands that take `--url` (`status`, `file`, `pair`, `devices`, `questions`, `usage`, `validator-metrics`) resolve the daemon as `--url`, then `HBOARD_URL`, then `daemon.addr` if that address answers, then `listen` from `~/.hboard/daemon.yaml`, then `http://127.0.0.1:7878`.

`up`, `enroll`, and `token` have no `--url`. They resolve `HBOARD_URL`, then `daemon.addr` if that address answers, then `listen` from `~/.hboard/daemon.yaml`, then `http://127.0.0.1:7878`.

Use the URL `hboard up` prints, or set `HBOARD_URL`. A fresh `hboard init`, and `hboard up` when `~/.hboard/daemon.yaml` is missing, bind `127.0.0.1:0` and write that free port into `listen`. `http://127.0.0.1:7878` is only the last fallback above, and the `listen` default in the table when that key is omitted.

The daemon binds to `127.0.0.1` by default. Put it on a tailnet and set `listen` yourself. Do not expose it to the internet. A wildcard `listen` (`0.0.0.0` or `::`) needs `listen_all_interfaces: true`. `hboard up` never prints `http://0.0.0.0:...`. With no `public_url` it prints a next line asking you to set `public_url` to the address other devices use. `hboard doctor` warns about the same. Non-loopback, non-tailnet peers are refused before use (`100.64.0.0/10` and `fd7a:115c:a1e0::/48` are the tailnet ranges). Five failed logins from one address within a minute get `429`. An `https` `public_url` sets `Secure` on the UI cookie, and that host is accepted by the Origin check.

### Runners and agents

`hboard-runner` is the owner-local session runner. `hboard runner run` drives configured sessions until stopped. `hboard runner stop` writes a persistent stop marker. After the runner has exited, `hboard runner resume` clears that marker and launches nothing. It is safe to repeat. Start again with `hboard runner run`. Recovery notes: [DN-374](docs/DECISIONS.md#dn-374--runner-stop-diagnostics-and-submit-permissions).

When you start an agent and it connects through the MCP shim, it uses `attach`, the built-in session adapter. Further adapters are described in [`docs/plans/11-session-adapters.md`](docs/plans/11-session-adapters.md).

Owner guides (install HBoard first):

- OpenCode, pinned install, spend and limit controls: [`docs/OPENCODE_GETTING_STARTED.md`](docs/OPENCODE_GETTING_STARTED.md)
- T3 Code and Cursor: [`docs/T3_GETTING_STARTED.md`](docs/T3_GETTING_STARTED.md)
- ACP agents such as `opencode acp`: [`docs/ACP_GETTING_STARTED.md`](docs/ACP_GETTING_STARTED.md)

`agent_token_env` is a field of the ACP role under `projects.<project>.<role>` in `~/.hboard/runner.yaml`. It names the environment variable that holds the enrolled token. The runner does not mint tokens; enroll one with `hboard enroll`. A missing field or an empty variable stops the session with `E-RUN-149` (`hboard explain E-RUN-149`). The complete runner.yaml example is in [`docs/ACP_GETTING_STARTED.md`](docs/ACP_GETTING_STARTED.md).

Runner error codes (`E-RUN-*`), including OpenCode `max_seconds` and `daily_tokens` and ACP limits, are in [`docs/CONFIG_ERRORS.md`](docs/CONFIG_ERRORS.md). An unconfigured runner names `~/.hboard/runner.yaml` and `hboard explain E-RUN-001`.

### MCP tools

Default tools (no `HBOARD_EXPERIMENTAL`): `join`, `claim_next`, `heartbeat`, `request_approval`, `record_learning`, `report_papercut`, `read_item`, `list_items`, `add_fact`, `submit`, `verify`, `propose_document`.

`HBOARD_EXPERIMENTAL=1` also lists `ask`, `answer_question`, `pass_up`, `landing_acquire`, `landing_record`, `peek_work`, `wait_for_work`. `ask` is granted to every role. `answer_question` and `pass_up` need `coordinate` on the role. The shipped examples do not list it. Arguments and results: [`docs/MCP_REFERENCE.md`](docs/MCP_REFERENCE.md).

### Failpoints

Crash tests inject a named failpoint and kill the process mid-write. Build with the Cargo feature `failpoints` and set `HBOARD_FAILPOINT`. A production binary has no failpoint path. The gate builds that feature. See `bash scripts/verify.sh`.

### Doctor

`hboard doctor` is the local health check described under Operate. `--json` prints the checks as a JSON array. `--project <name>` limits the check to one project from `~/.hboard/daemon.yaml`.

### Packaging

`bash scripts/release.sh` (or `fish scripts/release.fish`) builds the UI (`bash app/scripts/setup.sh`, then `bash app/scripts/build.sh`), then both release binaries. It stops if `app/dist/index.html` is missing or the binary still embeds the placeholder. The archive lands in `dist-release/` (gitignored).

`bash scripts/install.sh --project-dir <repo> <release-dir-or.tar.gz>` (or `fish scripts/install.fish` with the same arguments) checks `SHA256SUMS`, installs matching `hboard` and `hboard-runner` side by side in `~/.local/bin` unless you pass `--prefix`, and installs a user-level service for the daemon only. Both `--project-dir` (the service working directory) and the release argument (an unpacked release directory or a `.tar.gz`) are required. Uninstall (`bash scripts/uninstall.sh` or `fish scripts/uninstall.fish`) removes both executables and leaves `~/.hboard`, including runner configuration, untouched. The scripts do not use sudo or the network. Publishing stays an owner action ([`docs/RELEASE.md`](docs/RELEASE.md)).

Service files: `packaging/hboard.service` and `packaging/dev.hboard.daemon.plist`.

To rebuild an existing user-level install from this checkout, run `bash scripts/rebuild.sh --dry-run` first. `--sandbox` is a disposable rehearsal. Replacement, backup retention, and rollback: [`docs/RELEASE.md`](docs/RELEASE.md#rebuild-a-local-install).

For a local UI-embedded binary without the release scripts:

```sh
bash app/scripts/setup.sh
bash app/scripts/build.sh
cargo build --release
```

`crates/hboard/build.rs` embeds `app/dist/` when it contains `index.html`, otherwise `app/placeholder/`. `/` always redirects to `/app/`. On a running daemon, `hboard status --json` or `GET /v1/status` shows `app.source` and the bundle hash. The built UI reports `dist`. `HBOARD_APP_DIR` reports `dir`.

### Security

Role tokens are stored hashed. Approvals need the web UI cookie. Role tokens are refused there. The daemon binds to loopback by default and refuses a non-loopback, non-tailnet `listen` unless `listen_all_interfaces: true`. UI and owner routes answer `403 source_not_allowed` outside loopback and the tailnet ranges. Agent sessions run commands with your rights. HBoard coordinates agents and is not a sandbox. Claude Code permissions are a dialog. Codex `workspace-write` can write the whole working directory. `hboard enroll` writes the role token to `~/.hboard/env/<role>.env` (mode 600). Any same-user process can read that file. The token is not placed in harness files, argv, logs, or the process argument list. Threat model: [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md).

### Troubleshooting

| Symptom | What to run |
| --- | --- |
| Command says start the daemon | `hboard up` |
| Address answers but is not this daemon (`up` exits 3) | Check `HBOARD_URL` and `listen` |
| Version or commit mismatch | `hboard restart` |
| Placeholder page at `/app/` | `bash app/scripts/build.sh`, then rebuild the binary |
| Config rejected | `hboard validate`, then `hboard explain <CODE>` |
| Phone cannot open the UI | Set `public_url` and `listen_all_interfaces`, then `hboard pair` |
| `same_family` on verify | Enroll the reviewer on the other model family |
| Enroll exits 4 | `hboard enroll <role> --machine <machine> --rotate` |
| Runner will not start after a stop | `hboard runner resume`, then `hboard runner run` |
| ACP session stops with `E-RUN-149` | `hboard explain E-RUN-149` |
| Unsure the install is healthy | `hboard doctor` |
| About to upgrade the schema | `hboard backup --project default --out before-upgrade.db` |

## Development and testing

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
bash scripts/verify.sh
bash scripts/e2e.sh
bash app/scripts/ui-verify.sh
bash app/scripts/e2e-ui.sh layout
```

`bash scripts/verify.sh` is the full gate: tests, the failpoints build, clippy, dependency rules, and a daemon probe. `bash scripts/e2e.sh` runs the end-to-end scenarios. Ignored tests run there. `bash app/scripts/ui-verify.sh` type-checks, lints, and unit-tests the app. `app/scripts/e2e-ui.sh` needs `HBOARD_BIN` (a binary built with the UI), `BUN`, `CHROME`, and `sqlite3`. Scenarios include `layout`, `world`, `decisions`, `faults`, `live`, and `sessions`. See [`app/README.md`](app/README.md).

The quality gate for agents working in this repo is [`AGENTS.md`](AGENTS.md).

The release workflow runs its own checks before publishing. The repository owner runs the full local gate before tagging. See the [release checklist](docs/RELEASE.md).

The E2E runner reports temporary entries left by each test file. The default volume run measures inbox latency at 5,000 pending approvals and keeps the debug p95 budget at 200 ms. To measure 500 pending approvals: `HBOARD_E3_PENDING=500 cargo test -p hboard --test e2e_volume -- --ignored --nocapture`.

### Layout

```
crates/
  hboard-core/     engine, domain types, Store, config, guards, leases, clock
  hboard-sqlite/   SQLite adapter (the only crate that uses rusqlite)
  hboard-mcp/      stdio MCP shim and tool table (also a standalone binary)
  hboard/          hboard binary: CLI, grants, daemon, pairing, embedded app
app/               web app, scripts, tests, app/docs/
examples/hboard/   example project used as the source of the domain templates
templates/         domain templates embedded in the hboard binary
docs/              architecture, conformance, decisions, gaps, backlog
scripts/           verify, e2e, demo, release, install (fish and bash)
packaging/         user service files
```

### Rules

- `hboard-core` is synchronous and does not depend on HTTP, MCP, or SQLite.
- `hboard-mcp` depends on no other HBoard crate. Only `hboard-sqlite` depends on rusqlite. Check with `cargo tree -p hboard-mcp` and `cargo tree -i rusqlite`.
- Time comes from an injectable clock. Tests use a fake one. No test depends on wall-clock time, a fixed port, or a fixed path.
- Every new dependency gets a line in [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).
- No `unwrap` or `expect` in non-test code.
- Every change updates the matching rows of [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md) and [`docs/TEST_MATRIX.md`](docs/TEST_MATRIX.md).
- Another storage adapter implements `Store` from `hboard-core` and passes the conformance suite on the `testing` feature unchanged.

### Docs map

Reading order: [`docs/README.md`](docs/README.md).

| File | Why |
| --- | --- |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Processes, lifecycle, guards, crate graph |
| [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md) | What is covered, by test name |
| [`docs/DECISIONS.md`](docs/DECISIONS.md) | Design choices |
| [`docs/KNOWN_GAPS.md`](docs/KNOWN_GAPS.md) | Open gaps |
| [`docs/BACKLOG.md`](docs/BACKLOG.md) | Planned work |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | Order of work |
| [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) | What the daemon defends against |
| [`docs/CONFIG_ERRORS.md`](docs/CONFIG_ERRORS.md) | Stable error codes |
| [`docs/MCP_REFERENCE.md`](docs/MCP_REFERENCE.md) | MCP tools |
| [`docs/FIELD_TEST.md`](docs/FIELD_TEST.md) | First real two-machine run |
| [`docs/DOGFOOD.md`](docs/DOGFOOD.md) | Running this repo's work through HBoard |
| [`app/README.md`](app/README.md) | Building and testing the web app |

Filing, crash tests, backup and restore, `hboard doctor`, limits, export, and token lifecycle are built ([`docs/CONFORMANCE.md`](docs/CONFORMANCE.md)). Next is the field test, then the items in [`docs/BACKLOG.md`](docs/BACKLOG.md).

## Project status

**v0, under active development.** Open gaps: [`docs/KNOWN_GAPS.md`](docs/KNOWN_GAPS.md). The engine, shim, daemon, and web app (served at `/app/`) are tested. A real two-machine Claude Code and Codex run is the next milestone ([`docs/FIELD_TEST.md`](docs/FIELD_TEST.md)).
