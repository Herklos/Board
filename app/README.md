# The HBoard web app bundle

The daemon serves the built Exact web app at `/app/`. The bundle is public so
the app can load before asking for a login. Owner data stays behind authentication.

## Build a binary with the UI

From the repository root, run the setup and build scripts for the pinned Exact UI
before compiling HBoard.

```sh
bash app/scripts/setup.sh
bash app/scripts/build.sh
cargo build --release
```

`../crates/hboard/build.rs` embeds the generated app/dist directory only if it
contains an index.html when Cargo builds the binary. Otherwise it embeds the
committed `placeholder/` bundle. Run `hboard status --json` against the daemon
or check `GET /v1/status` for `app.source`. The built UI reports `dist`.
`/` always opens `/app/`. A placeholder build serves a minimal page there that
says the app was not built.

For development, `HBOARD_APP_DIR=<folder>` reads from the given folder on each
request and reports `dir`. The daemon requires an index.html in that folder.
See the [UI guide](./docs/UI.md) for tooling prerequisites, the demo server, and
browser integration tests. Run `bash scripts/ui-verify.sh` from the app directory
to verify the bundle.
