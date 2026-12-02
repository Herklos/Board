# Release checklist (by hand; no CI)

`bash scripts/release.sh` and `fish scripts/release.fish` build a host archive.
They do not tag, push, or publish. Publishing is an owner action.

## What the scripts do

1. The tracked tree must be clean (`git diff --quiet` and `git diff --cached --quiet`). Untracked files are left alone.
2. The UI is built first with `bash app/scripts/setup.sh` and `bash app/scripts/build.sh`. A missing `app/dist/index.html` stops the script. `cargo build --release --locked` follows. The binary must report `app.source` `dist`. A placeholder bundle is not a release.
3. `bash scripts/verify.sh` runs next. The script stops when verify fails.
4. The archive is `dist-release/hboard-<version>-<os>-<arch>.tar.gz` plus `dist-release/SHA256SUMS`. The version is the hboard package version. `uname` names the OS and the arch. There is no cross build.
5. `bash scripts/install.sh` or `fish scripts/install.fish` installs from that archive or from an unpacked directory. It checks SHA256SUMS before it copies the binary or writes a unit. It does not use the network. The default prefix is ~/.local. `--prefix` overrides it. `--project-dir` is the service working directory. A second run is safe. `--force` backs up an existing unit and still does not replace the daemon config, the token store, or a database.
6. The service is user-level. No sudo. macOS: `~/Library/LaunchAgents/dev.hboard.daemon.plist`. Linux: `systemctl --user` and `~/.config/systemd/user/hboard.service`. If a daemon for this home is already running, the installer leaves it running and prints `hboard restart` and `hboard stop`. Uninstall is `bash scripts/uninstall.sh` or `fish scripts/uninstall.fish`. It does not delete the daemon home.

## Checklist (owner)

1. `git pull --ff-only` on main; working tree clean.
2. `bash scripts/verify.sh` prints `VERIFY OK <n> tests` on this exact tree.
3. Clean-clone proof: clone into a temp dir, `cargo test --workspace` three
   times, all green (R1).
4. `hboard doctor` on the example config exits 0 or only warnings you accept.
5. Update CHANGELOG.md: move `0.1.0-dev` under a version heading, add the
   release date, keep the keep-a-changelog sections.
6. Bump `version` in the workspace crates' Cargo.toml (all four at once) and
   commit `release: <version>`.
7. Run verify again on the bumped tree.
8. Tag: `git tag -a v<version> -m "HBoard <version>"` and push the tag.
   Do not publish crates or change repository settings from an agent session;
   publishing is an owner action.
