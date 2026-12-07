# Release checklist (by hand; no CI)

`bash scripts/release.sh` and `fish scripts/release.fish` build a host archive.
They do not tag, push, or publish. Publishing is an owner action.

## What the scripts do

1. The tracked tree must be clean (`git diff --quiet` and `git diff --cached --quiet`). Untracked files are left alone.
2. The UI is built first with `bash app/scripts/setup.sh` and `bash app/scripts/build.sh`. A missing `app/dist/index.html` stops the script. `cargo build --release --locked -p hboard --bins` follows. The binary must report `app.source` `dist`. A placeholder bundle is not a release.
3. `bash scripts/verify.sh` runs next. The script stops when verify fails.
4. The archive is `dist-release/hboard-<version>-<os>-<arch>.tar.gz` plus `dist-release/SHA256SUMS`. The version is the hboard package version. `uname` names the OS and the arch. There is no cross build. Both executables are in `bin/` with mode 0755 and individual entries in the inner `SHA256SUMS`; the outer `SHA256SUMS` covers the archive.
5. `bash scripts/install.sh` or `fish scripts/install.fish` installs from that archive or from an unpacked directory. It verifies both executable checksums and matching `--version` output before installing the pair side by side in `<prefix>/bin` or writing a unit. Install or update using a release that contains both executables. It does not use the network. The default prefix is ~/.local. `--prefix` overrides it. `--project-dir` is the service working directory. A second run is safe. `--force` backs up an existing unit and still does not replace the daemon config, the token store, or a database.
6. The service is user-level. No sudo. macOS: `~/Library/LaunchAgents/dev.hboard.daemon.plist`. Linux: `systemctl --user` and `~/.config/systemd/user/hboard.service`. If a daemon for this home is already running, the installer leaves it running and prints `hboard restart` and `hboard stop`. Uninstall is `bash scripts/uninstall.sh` or `fish scripts/uninstall.fish`. The runner is not a service. Uninstall removes both executables and retains `~/.hboard`, including the runner configuration.

## Rebuild a local install

From the source checkout, run `bash scripts/rebuild.sh --dry-run` to see
the target and planned actions. Use `--prefix DIR` if the intended install
is not the default or cannot be inferred. A loaded macOS service must
point at the selected executable.

Run `bash scripts/rebuild.sh --sandbox` to build the UI and both binaries and
start a demo in a temporary home. Press Enter or Ctrl-C to stop it.
`--keep` retains the rehearsal files.

Run `bash scripts/rebuild.sh` to replace the installed binary pair. The script
requires Bun 1.4.2, rebuilds changed UI inputs (`--force-ui` overrides the
cache), and checks that the binary embeds the real UI. It snapshots an
existing daemon home with `hboard backup --all`, keeps the five most
recent backup sets, and retains a complete previous pair as `hboard.prev` and `hboard-runner.prev`. A legacy install with only `hboard` does not provide a rollback pair.
It restarts a running daemon through its service manager when supervision
is detected. Use `--start` to start an inactive daemon after replacement.

If needed, run `bash scripts/rebuild.sh --rollback` with the same prefix.
Rollback restores the previous pair and attempts a restart; it
does not restore databases. If an older binary cannot open a newer schema,
stop the daemon and review the reported backup and restore commands
before restoring any data. Fish users can use `fish scripts/rebuild.fish`
with the same options.

## Checklist (owner)

1. `git pull --ff-only` on main; working tree clean.
2. `bash scripts/verify.sh` prints `VERIFY OK <n> tests` on this exact tree.
3. Clean-clone proof: clone into a temp dir, `cargo test --workspace` three
   times, all green (R1).
4. `hboard doctor` on the example config exits 0; review any warnings before releasing.
5. Update CHANGELOG.md: move `0.1.0-dev` under a version heading, add the
   release date, keep the keep-a-changelog sections.
6. Bump `version` in the workspace crates' Cargo.toml (all four at once) and
   commit `release: <version>`.
7. Run verify again on the bumped tree.
8. Tag: `git tag -a v<version> -m "HBoard <version>"` and push the tag.
   Do not publish crates or change repository settings from an agent session;
   publishing is an owner action.
