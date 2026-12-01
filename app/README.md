# The HBoard web app bundle

`app/dist/` is where a built web app goes. **Nothing builds it yet**: there is
no Exact, no Bun, no Node toolchain used by this repository's own code, and none
may be added without an owner decision. Until a later order builds a real app,
the daemon serves the committed `app/placeholder/` instead.

The daemon embeds whichever bundle exists at build time (see
`crates/hboard/build.rs`) and serves it under `/app/`. For development,
`HBOARD_APP_DIR=<folder>` makes the daemon read the files from that folder on
every request instead; the folder must contain an `index.html` or the daemon
refuses to start with `E-CFG-041`.

The bundle is served **without a login**, because the app has to load before it
can ask for one. It therefore contains no data and no secret, ever. Owner data
stays behind the cookie-protected `/` pages and `/v1/*` routes.

## Building the UI

Run `bash app/scripts/setup.sh` and `bash app/scripts/build.sh` from the
repository root to build the pinned Exact bundle. Run
`bash app/scripts/ui-verify.sh` to verify it. See the [UI guide](docs/UI.md)
for the demo server, direct daemon setup and browser integration tests.
