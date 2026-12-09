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
to verify the bundle. `HBOARD_BIN` must point at a built `hboard` (the default
is the debug build in the workspace `target` folder). Chrome must be installed. A missing binary or browser
stops the script and names the check that could not start.

`scripts/ui-verify.sh` runs, in order:

- the web bundle build
- the Exact web contract tests
- the Bun tests in the scripts folder
- app/scripts/check-source.ts, app/scripts/check-bundle.ts, app/scripts/check-web.ts, and app/scripts/check-inbox-all.ts
- app/scripts/check-layout.ts for all 12 fixture worlds
- app/scripts/check-settings.ts for those same 12 worlds
- app/scripts/check-domains.ts
- app/scripts/check-domain-templates.ts for the domain template catalogue, inline activation, and removal
- app/scripts/check-links-tags.ts for tags, dependency links, and the tag filter
- `scripts/check-real-daemon.sh`: real daemon through the dev proxy and directly, a loopback `public_url` pair on the wildcard daemon, and `pair_required` from this machine's tailnet address when one exists

`scripts/check-ui-order-2.sh` builds `hboard`, runs `scripts/ui-verify.sh`, then the Rust gate
(the repository verify script) with the built bundle present, then the phone-guide CLI checks.
The Rust gate is not part of `scripts/ui-verify.sh`.
