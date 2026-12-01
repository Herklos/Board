# HBoard UI report

## Done

| ID | Branch | Tests added | Result |
| --- | --- | --- | --- |
| U0 | `wip/ui-U0` | 0 | No-go. Parked with the spike and blocker. |
| U1–U8 | — | 0 | Skipped after U0. |

## Evidence

Exact checkout candidate `ee29a95e6de578726b076038159089f1957ff538`,
tested on 2026-12-01 with Bun 1.4.2. Setup, setup check, web-only setup and
the scaffold help all failed at the missing Rolldown import. See
[UI_SPIKE.md](UI_SPIKE.md) for commands and excerpts. Bundle sizes, headers, five
daemon runs and verification gate totals are unavailable.

## Test matrix

U0 ran CLI setup and scaffold probes on macOS arm64. No app, mock or
real-daemon tests ran.

## Unverified

The build, deep links, CSP, cookies, UI flows, browser and phone layouts,
zoom, screen readers, second-device pairing and tailnet behavior need
verification. S1 was present in the checkout baseline and was not
exercised. There was no final daemon contract comparison.

## Decisions

1. DN-U1. Use a separate Board checkout to avoid disrupting Rust work.
2. DN-U2. Keep the candidate SHA in the spike until a hello build passes.
3. DN-U3. Use the locally available pinned Bun 1.4.2 for the spike.

## Deviations

The spike stopped before scaffold, scripts, gate or tests because the
toolchain could not start within the order's download rules. A Rustup
toolchain query from the Exact checkout auto-installed stable 1.99.1.

## Next steps

1. Supply offline tooling or authorize Exact's locked build-time downloads.
2. Build the Exact scaffold from a clean checkout.
3. Prove the mount, CSP and same-origin session before choosing a pin.

## Blocked and skipped

U0 is parked on `wip/ui-U0`. See [UI_BLOCKED_U0.md](UI_BLOCKED_U0.md). U1–U8 depend on
U0 and were skipped.

## API requests

G1–G5 remain listed in the owner order. The formal API requests file
belongs to U1.

## Claims check

- `git diff --cached --stat` for the parked spike, report, progress and blocker.
- `git -C app/.exact rev-parse HEAD` for the candidate SHA.
- `cd app/.exact && ~/.bun-1.4.2/bin/bun scripts/exact.mjs setup --check`
  for the bootstrap error.
