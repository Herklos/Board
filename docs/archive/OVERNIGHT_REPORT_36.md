# WO-34: Local daemon maintenance

DN-112 covers PID-matched service management, non-migrating all-store
snapshots, and the local rebuild and explicit rollback. All 19 named
acceptance tests are listed in the [test matrix](../TEST_MATRIX.md#wo-34-daemon-maintenance).
There are no new dependencies or schema changes.

## Release script

The 67 removed lines move `prove_embedded` and its separator into the
common packaging script. The function itself compares byte for byte with
the version on main. The release driver already sourced the shared script
before calling it, and both call sites and the release argument parser
remain unchanged. The archive still includes the shared script, so its
contents and checksum change as expected; its layout does not.

The 20 existing N7 packaging tests passed, including the binary proof
and archive install. Release has no full dry-run mode: `--dry-run` prints
`release: unknown argument --dry-run` and exits 1 on both main and this
branch. Its read-only `--print-name` returned `hboard-0.1.0-darwin-arm64`
on both versions, and `--prove-binary` accepted the actual release binary.

## macOS rehearsal

Dry run, with the disposable prefix shortened below:

```text
Would check Exact pin and UI inputs, set up and build UI as needed
Would cargo build --release --locked --offline and prove the embedded UI
Would back up the daemon stores, retain five sets, swap <temporary prefix>/bin/hboard by rename, restart if running, and verify
```

Sandbox:

```text
UI up to date
Demo URL: http://127.0.0.1:52233/app/
Demo HTTP: 200
<title>HBoard</title>
<script type="module" data-entry src="/app/app-4_QPJQ74.js"
```

This was an HTTP inspection of the bundled page, not an interactive
browser sign-in. The sandbox filed its demo task and stopped after Enter.

Replacement and rollback ran against a temporary home and a user
LaunchAgent under `/tmp`. No existing launchd job was replaced. The
temporary job initially reported PID 18540 and was unloaded after the
checks. Relevant summary fields:

```text
hboard: restarted the daemon at http://127.0.0.1:52938 (pid 19413)
Rebuild summary
Installed: hboard 0.1.0 (a8ac553, schema 13)
Backup: /tmp/wo34-launchd.X7OYal/home/.hboard/backups/20261204T145144Z
Daemon status: version 0.1.0, commit a8ac553, schema 13, app.source dist
Doctor result: passed
launchd pid = 19413
```

```text
hboard: restarted the daemon at http://127.0.0.1:52962 (pid 19567)
Rebuild summary
Installed: hboard 0.1.0 (a8ac553, schema 13)
Backup: none
Daemon status: version 0.1.0, commit a8ac553, schema 13, app.source dist
Doctor result: passed
launchd pid = 19567
```

Both executables in the real swap were built from the same commit.
The isolated acceptance fixture separately proves that rollback restores
the previous executable bytes and that replacement changes the inode.
No live Linux or systemd user service was available; the systemd CLI
routing test used a fixture.
