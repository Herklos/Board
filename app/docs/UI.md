# HBoard web UI

## Setup and build

From the repository root, run `bash app/scripts/setup.sh` and
`bash app/scripts/build.sh`. Fish users can run
`fish app/scripts/setup.fish`. Setup uses the pinned Bun 1.4.2 binary,
a Git checkout of Exact at `app/exact.pin`, and Exact's pinned Rust tools.
Set `BUN` to the Bun executable if it is installed outside the default locations.
Set `CHROME` to a local Chrome executable for the web tests.

Build places the same web bundle for desktop and phone browsers under
`app/dist/`. It keeps Exact's `/app/` route base and packages a shell
whose asset URLs work at deep paths with HBoard's fixed CSP.

## Fonts

The browser loads IBM Plex Sans Latin1 regular and semibold from the app's
own origin. The two WOFF2 files total 44,036 bytes. The font license ships in
the assets. The browser falls back to system sans for characters outside
those files and uses system monospace for identifiers and fingerprints.
Exact's pinned Contract compiler accepts TTF and OTF as font sources.
The web manifest links the local [font stylesheet](../ui/assets/hboard-fonts.css)
to load the WOFF2 assets. The vendor files come from IBM Plex commit
`ba3013d72a8419a22c758cc51c44e04ac7ea565b`.

## Verify

Run `bash app/scripts/ui-verify.sh` (add `-v` for step-by-step output) to build the bundle, run the Contract
and Bun tests, check source storage and token contrast, scan bundle URLs,
and run the packaged app in the installed Chrome against a mock daemon.
See the [report](UI_REPORT.md) for the final test matrix and gaps.

## Run locally

Run `cargo build -q` to build the daemon, then run
`bash app/scripts/seed-demo.sh`. This creates a temporary project and HOME,
starts the daemon on an OS-assigned loopback port, and seeds two approvals
and two holds. Open the proxy or daemon URL it prints. The script prints
the location of the fixture secret file. Stop the demo with Ctrl-C.

For an existing local daemon, point `HBOARD_APP_DIR` at the absolute
`app/dist/` directory when starting it. Its app is at `/app/`. Run
`bun app/scripts/dev-proxy.ts --daemon http://127.0.0.1:<port>` for the
same-origin proxy if needed. The proxy uses its own loopback port. The
bundled Exact dev server is a separate origin.

Run `bash app/scripts/seed-demo.sh --check` for the Chrome integration
scenario through the proxy. Use `--check-direct` for the daemon's own
static serving path. Both modes seed real records through `hboard file`
and the MCP shim. They compare owner-read state after browser actions and
clean up their processes and fixture directories.

## Source layout and pin

The Contract in `app/ui/app.contract` owns the routes and views. Its
TypeScript answer module connects the typed transport, session, polling,
and each screen's data projection. `app/ui/app.forma` holds the palette.
`app/ui/strings.ts` holds app labels and decision messages.

Bump Exact on `ui/exact-bump`, starting with a fresh ignored Exact
checkout. Validate the candidate build and CSP probes before changing
`app/exact.pin`. Record the new commit and date in the UI report.

The Rust gate includes a check for the embedded placeholder. Run
`bash scripts/verify.sh` from a checkout without `app/dist/` for that
test, then use the UI gate and direct-daemon scenario to check the built
bundle.

## Real-daemon stress checks

Build the app and daemon with the pinned setup, then run the checks below from the repository root. They use the installed Chrome, a fresh loopback daemon and a temporary fixture directory for each world. The layout check writes images under `app/.work/z2/` and prints one JSON record per screen and viewport. World names are `empty`, `solo-day`, `overnight`, `crowded`, `hostile`, `multilingual`, `many-projects`, `degraded` and `unreadable`. `unreadable` has no approvals or holds; with `--mock-loop` (layout) and in `agents` its inbox carries `stuck_sessions: null`, the DN-104 "could not read" state.

```bash
bash app/scripts/e2e-ui.sh world crowded
bash app/scripts/e2e-ui.sh layout solo-day
bash app/scripts/e2e-ui.sh layout solo-day 160 record --assert-width
```

Order 5 adds these independent real-daemon probes. The session probe uses Chrome's native **Pair** button. It exits unsuccessfully when the daemon rejects the form.

```bash
bash app/scripts/e2e-ui.sh decisions
bash app/scripts/e2e-ui.sh faults
bash app/scripts/e2e-ui.sh live      # Twenty minutes, with a JSON sample every iteration
bash app/scripts/e2e-ui.sh sessions
```
