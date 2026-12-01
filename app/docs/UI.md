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

Run `bash app/scripts/ui-verify.sh` to build the bundle, run the Contract
and Bun tests, check source storage and token contrast, scan bundle URLs,
and run the packaged app in the installed Chrome against a mock daemon.
See the [report](UI_REPORT.md) for the final test matrix and gaps.
