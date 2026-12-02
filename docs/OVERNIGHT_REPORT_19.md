# Work order 19: routing, drift, and the backup mirror

PL-12 through PL-15, on top of `fea5880` (N4 / DN-92 and PL-51). Feature commit `401a6b7`. Decisions used are DN-53 through DN-58 only. DN-52, DN-79, DN-91, and DN-92 were already on main and were kept. PL-51 was kept. None of those numbers were reused.

## PL-12 routing and validation

`~/.hboard/daemon.yaml` accepts `adapters:` and a per-project `content:` map. A project with no `content:` section still uses the SQLite content store for every kind. Validation prints `file:line: message`. Codes E-CFG-050 through E-CFG-055 are in `docs/CONFIG_ERRORS.md`, with fixtures in `crates/hboard-core/tests/routing_config.rs`. `hboard doctor` lists each adapter's capabilities and fails on a refused route. `GET /v1/settings` adds `engine_adapter`, the routed names in `content_adapters`, and `content_routing`. Only the `sqlite` adapter type is built. Tests register a fake type on `AdapterCatalog`.

## PL-13 drift detection

Reconcile runs in the daemon sweeper after the publish sweep, and on `GET /v1/records/{id}`. It marks a document drifted only when the routed adapter reports `external_edit_detection` and the observed digest differs from the approved digest. Drifted documents are excluded from canon selection. Needs-you offers adopt and overwrite. Adopt stages a proposed revision and leaves the approved revision untouched. Overwrite republishes the approved revision and clears the open flag. Neither choice writes approved content directly. An adapter that cannot detect edits never marks drift. A publish that fails once still publishes exactly once after it is due. Tests are in `crates/hboard/tests/pl13_drift.rs`.

There is no separate document GET. Drift is reported on the existing record route.

## PL-14 backup mirror

A set is a `VACUUM INTO` snapshot, an NDJSON tail in the `hboard export` format for events strictly after that snapshot's last event id, and `manifest.json`. No compression. Targets are `dir` (a path) and `command` (an argv list). The daemon runs `command` with `Command`, not a shell. The child environment is cleared and then contains only `HBOARD_BACKUP_DIR` and `PATH`. A target failure is recorded with its time and does not fail the snapshot. Retention (`keep.daily`, `keep.weekly`) never deletes the newest set or the newest verified set. `hboard mirror status`, `hboard mirror run`, `hboard mirror verify`, and `hboard restore --project <p> --from-mirror <target>` are implemented. Verify restores the newest set into a temporary directory, checks integrity, schema, and row counts, then marks that set verified. Restore keeps the existing guards (live database, newer schema, corrupt file) and checks manifest hashes. Files are mode 0600 and directories are mode 0700. Devices and token stores are opt-in. A file named `ui-secret` is never copied. `docs/THREAT_MODEL.md` row 20 says what a backup contains and why `include` for devices or tokens needs an encrypted target. The mirror does not encrypt.

## PL-15 visibility

`hboard doctor` warns when a schedule and at least one target are configured and the newest verified set is missing, or older than twice the snapshot schedule. `GET /v1/settings` adds a read-only `backup` object: target name and type, `last_success`, `last_failure`, `newest_set_age_seconds`, `newest_set_bytes`. The browser does not receive a path, a command argv, or `last_error`. `hboard mirror status` may print a dir path and the last error. It never prints argv.

## Decisions

Appended after DN-92:

- DN-53 routing and validation codes
- DN-54 capability requirements, SQLite as the only built adapter
- DN-55 drift flag, canon exclusion, adopt and overwrite
- DN-56 backup set format and dir and command targets
- DN-57 retention and verify
- DN-58 settings and doctor visibility

## Migration

Migration 10, name `content drift`, creates `content_drift`. `SCHEMA_VERSION` is 10. Fetched `origin/main` at `fea5880` immediately before this report: the highest migration there is still 9 (`agents.memberships`). Migrations 8 and 9 were not rewritten. The memberships column was not edited.

## UI API notes

Appended at the end of `app/docs/UI_API_REQUESTS.md`. The historical settings example was left as it was.

- PL-12. `content_routing` on `GET /v1/settings`: group, adapter, capability names. A missing `content:` section is one row, `default` to `sqlite`.
- PL-13. `drifted` on `GET /v1/records/{id}`. `drift` on `GET /v1/needs-you` after `waiting_spec_rows`. `POST /v1/documents/{id}/drift` with `adopt` or `overwrite`, and the status codes.
- PL-15. `backup` on `GET /v1/settings`. Name and type only.

## Gate

Rebase onto `fea5880` touched Rust (`store/mod.rs`, `hboard-sqlite`, `cli.rs`, `doctor.rs`, `c8_projects.rs`), so the gate was rerun. The first attempt died while creating temp directories (`Input/output error`, disk full). After `cargo clean` of this worktree's target, with incremental compilation off:

```text
== build + cargo test --workspace
   tests: 425 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 378 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 803 tests (default 425 + failpoint 378)
```

`bash scripts/verify.sh` exited 0. The binary used below is that `target/debug/hboard`.

## Real daemon

Temp home, port 0, dir target `disk`. The daemon was the pid started here and was stopped before the database was deleted. Doctor exit 1 is the placeholder-bundle warning. Integrity and schema are ok. There is no fail line.

```text
HOME=/tmp/hboard-wo19-home-ZnyzJo
BIN=/Users/user/.t3/worktrees/Board/t3-48607cb2-725e882af2ec3cfa/target/debug/hboard
daemon pid 53498
listening on 127.0.0.1:56091
=== mirror run ===
mirror run exit 0
=== mirror status ===
target disk type dir last_success 1796238783 last_failure none path /tmp/hboard-wo19-home-ZnyzJo/mirror-disk newest_age 0s newest_bytes 190924
newest set age 0s bytes 190924
=== mirror verify ===
mirror verify exit 0
daemon stopped
database deleted
=== restore --from-mirror disk ===
restored /tmp/hboard-wo19-home-ZnyzJo/proj/board.db from mirror disk
restore exit 0
=== doctor ===
warn embedded app bundle: placeholder -- build the UI with bash app/scripts/setup.sh and bash app/scripts/build.sh, then rebuild the binary with cargo build --release
ok daemon.yaml parses
ok listen 127.0.0.1:0 is loopback
ok ui-secret mode is 0600 or stricter
ok devices.db mode is 0600 or stricter
info devices.db schema 1 with 0 active device(s)
ok system clock is past 2025-01-01
info claude found on PATH
info codex found on PATH
ok hboard found on PATH
info adapter sqlite capabilities: durable_write, markdown_body, typed_links, revision_history
ok project default: .hboard validates
ok project default: db mode (and the role tokens inside, C8) is 0600 or stricter
ok project default: db integrity ok
ok project default: schema version 10 <= binary 10
ok project default: no stale leases
ok project default: no orphan steps or verdicts
ok project default: no holds
ok project default: no long-pending approvals
ok project default: repo_path is a git repository
ok project default: trunk branch 'main' exists
doctor exit 1
ASSERT OK: integrity and schema are not fail
```

## Open points

- A tail refresh updates the local set and dir copies. It does not run command targets again.
- The mirror does not compress and does not encrypt. Including devices or tokens copies credential material and needs an encrypted target that this order does not provide.
- Needs-you field order is `approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`. A later questions array appends after `drift`.
- `crates/hboard/tests/s1_app.rs` expects the DN-41 redirect to `/app/` for every embedded bundle, including the placeholder. This worktree has no `app/dist`. `root()` was not changed.
- On a dev build, doctor exit 0 is not the cleanliness check. The placeholder bundle is a warning. Fail is the bar for integrity and schema.

## What this order did not do

- No adapter type other than SQLite.
- No UI for adopt or overwrite.
- No new dependency and no compression crate.
- No new migration number besides 10. Migrations 8 and 9 were not rewritten.
- Did not edit README usage, `docs/FIELD_TEST.md`, `docs/DOGFOOD.md`, `scripts/demo.sh`, `scripts/demo.fish`, `scripts/verify.sh`, or `docs/plans/`. The only `app/` edit is the append to `app/docs/UI_API_REQUESTS.md`.
- Did not write report 22. Did not take DN-59 or higher.
- No GitHub CI and no force-push.
