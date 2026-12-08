# Release checklist

`bash scripts/release.sh` and `fish scripts/release.fish` build a host archive.
They are for local builds. The repository owner starts publication by pushing an annotated release tag.

## What the scripts do

1. The tracked tree must be clean (`git diff --quiet` and `git diff --cached --quiet`). Untracked files are left alone.
2. The UI is built first with `bash app/scripts/setup.sh` and `bash app/scripts/build.sh`. A missing `app/dist/index.html` stops the script. `cargo build --release --locked -p hboard --bins` follows. The binary must report `app.source` `dist`. A placeholder bundle is not a release.
3. The default local build runs the local gate next and stops on failure. For release sign-off, run the gate in stages as described below so the live launchd test is excluded.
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

## Upgrade a v0.1.0 database

`bash scripts/upgrade-test.sh` checks a real v0.1.0 database against the candidate binary. Pass the candidate as `HBOARD_BIN`. Omit `V010_BIN` to download the official v0.1.0 archive for this host (`darwin-arm64` or `linux-x86_64`) into `${XDG_CACHE_HOME:-$HOME/.cache}/hboard-upgrade-test/` and check it against the release `SHA256SUMS`. On darwin-arm64 the script also checks the binary against the pinned official sha256. Set `HEAVY_LOCK` to a `lockf` path to hold that lock only while a daemon is starting.

The script uses a temporary home and an ephemeral loopback port. It files data with v0.1.0, migrates with the candidate (schema 22, record tags), checks `GET /v1/board` and `GET /v1/tags`, restores `hboard backup` into a second home, and records what v0.1.0 does on the pre-migration copy and on the migrated database. The last line is `UPGRADE OK` when every check passed.

## Checklist (owner)

1. Update main with `git pull --ff-only` and confirm the working tree is clean.
2. Run the full local gate on this tree in stages. Follow the order in [the verification script](../scripts/verify.sh) for workspace tests, the failpoints pass, formatting, both Clippy passes, dependency checks, and daemon configuration and shim probes. Defer the packaging and README checks to the end. In the workspace and failpoints passes, exclude the entire packaging test target by skipping its test names. Run only the safe packaging cases by exact name, using isolated homes, ephemeral loopback ports, and service-manager shims where applicable. Never run `launchd_restarts_the_daemon_it_started`. Then run the README checks, with the UI gate immediately before them if the release touches the app.
3. Repeat the workspace test pass three times in a temporary clean clone (R1), with the same packaging exclusions. All three passes must be green.
4. Run `hboard doctor` on the example configuration. Require exit 0 and review any warnings.
5. Update [the changelog](../CHANGELOG.md) with a dated heading in the form `## [<version>] - YYYY-MM-DD`. The workflow extracts the release notes from this section.
6. Set the same version in all four crate manifests, update the lockfile, and commit as `release: <version>`.
7. Repeat the staged local gate on the versioned commit. The repository owner runs this gate locally even when CI passes.
8. The repository owner creates and pushes an annotated tag on the checked commit.

   ```sh
   version=0.1.0 # Set to the version being released.
   git tag -a "v$version" -m "HBoard $version"
   git push origin "refs/tags/v$version"
   ```

## GitHub release workflow

The [release workflow](../.github/workflows/release.yml) checks the tag against all four crate versions and requires the dated changelog entry. It runs the Rust checks, builds the UI, and packages and smoke-tests four archives for `darwin-arm64`, `darwin-x86_64`, `linux-x86_64`, and `linux-aarch64`.

After the checks pass, the workflow generates `SHA256SUMS` and validates it against the archives. It attests all four archives and the checksum file, uploads the five files to a draft release, and compares GitHub's asset names and sizes with the expected list. It publishes automatically only after that comparison succeeds. A failed asset check leaves the release in draft.

A manual run (`workflow_dispatch`) is a dry run. It runs verification, builds the UI and all four archives, and uploads build artifacts to the workflow run. Attestation and release publication run only on a tag push.

## Verify the published release

Use a fresh directory to download the five public assets. Check their hashes and verify the provenance for every file against the release workflow.

```sh
version=0.1.0 # Set to the published version.
gh release view "v$version" --repo Herklos/Board --json isDraft,assets,url
gh release download "v$version" --repo Herklos/Board --pattern 'hboard-*.tar.gz' --pattern SHA256SUMS
shasum -a 256 -c SHA256SUMS
for file in hboard-*.tar.gz SHA256SUMS; do
  gh attestation verify "$file" --repo Herklos/Board --signer-workflow Herklos/Board/.github/workflows/release.yml || exit 1
done
```

Confirm that the release is public and lists exactly the four platform archives and `SHA256SUMS`. On a supported host, try the [installer](../README.md#install) with `--version` and `--verify-attestation` in an isolated home and confirm that both executables report the released version.

## Withdraw a bad release

The repository owner returns a published release to draft with `gh release edit "v$version" --repo Herklos/Board --draft`. Keep the tag at its original commit. Never move or delete it. Fix the issue in the next version, then run the checklist and publish under a new tag.
