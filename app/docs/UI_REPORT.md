# HBoard UI report

## Done

Work is on `ui/U8`. The branch adds the five responsive Exact screens and
the local web build and verification tools. The UI checkpoint tags identify
the tested commits for each increment. Amendment 1 kept the branch separate
from `main`.

| ID | Checkpoint | Gate tests added | Minutes | Work |
| --- | --- | ---: | ---: | --- |
| U0 | `checkpoint/ui-U0` | 8 | 12 | Pinned Exact and verified the strict-CSP static build. |
| U1 | `checkpoint/ui-U1` | 24 | 8 | Typed transport, route shell, login, project selection and fixtures. |
| U2 | `checkpoint/ui-U2` | 4 | 4 | Needs you list, filters, route selection and polling. |
| U3 | `checkpoint/ui-U3` | 3 | 6 | Approval and hold actions, conflict handling and status focus. |
| U4 | `checkpoint/ui-U4` | 3 | 2 | Read-only Board, record detail, mobile filter and paging. |
| U5 | `checkpoint/ui-U5` | 2 | 2 | New item form and form-scoped idempotency. |
| U6 | `checkpoint/ui-U6` | 2 | 3 | Feature-detected Devices, revoke and temporary pairing. |
| U7 | `checkpoint/ui-U7` | 1 | 5 | Keyboard checks, 320px layout, local fonts and measured budgets. |
| U8 | `checkpoint/ui-U8` | 2 | 6 | Real daemon fixtures, browser integration and handoff. |

## Evidence

- U0 went ahead with Exact `ee29a95e6de578726b076038159089f1957ff538` on
  2026-12-01 and Bun 1.4.2. A clean clone reproduced the build under the
  fixed CSP. See the [spike](UI_SPIKE.md) for detailed answers and outputs.
- `UI VERIFY OK 49 tests`.
- `VERIFY OK 516 tests (default 267 + failpoint 249)`.
- The final bundle was 638,882 bytes raw and 190,671 bytes gzip, with
  budgets of 1,277,558 and 381,268. The two self-hosted IBM Plex files
  contributed 44,036 raw bytes.
- Chrome 158.0.8127.88 ran complete sign-in, inbox, approval, rejection,
  release, reopen, withdrawal, item creation and event polling scenarios
  against five fresh daemons. Three used the daemon's own static server.
  Two used the proxy. The scripts checked owner state after each write.
- The daemon and proxy sent the required `Content-Security-Policy`,
  `X-Content-Type-Options` and `Referrer-Policy` values byte for byte.
  Chrome reported zero CSP violations on the tested paths.

## Test matrix

| ID | Layers | Coverage |
| --- | --- | --- |
| U0 | Contract, Bun, browser, real daemon | Static mount, root and deep breakage before packaging, fixed headers, session probe, Exact transport, clean clone and deterministic output. |
| U1 | Bun, Contract, mock browser | API request and error handling, session routing, six sign-in form scenarios, no session storage and 18 contrast pairs. |
| U2 | Bun, mock browser | Data fallbacks, poll backoff, inbox order and tabs, 390/1280px geometry, keyboard selection, error, retry, empty and Live. |
| U3 | Bun, mock browser | Payloads, summary conflict, double activation, empty rejection, Escape, status focus and second-tap hold withdrawal. |
| U4 | Bun, mock browser | Grouping, legacy JSON, missing records, mobile status filter and 200-row paging. |
| U5 | Bun, mock browser | Field validation, request encoding, conflict retention and idempotency keys. |
| U6 | Bun, mock browser | Expiry fallback, 404 feature detection, revoke confirmation and ephemeral pairing. |
| U7 | Mock browser, bundle gates | Tab stops, reduced-motion browser preference, 320px width and local WOFF2 loading. |
| U8 | Bun, mock browser, real daemon | Fully qualified hold IDs, conflict classes, hostile-text rendering and five seeded end-to-end runs. |

## Unverified

Real phones, other browsers, 200% browser zoom, screen readers and tailnet
access remain unverified. Pairing and revocation were exercised against a
mock. The baseline has no real S5 device endpoints. Automated keyboard
coverage used the principal controls on each screen. Dark mode has no
separate design.

## Decisions

1. DN-U1. Use a separate Board checkout to avoid disrupting Rust work.
2. DN-U2. Set the Exact pin after a successful web build.
3. DN-U3. Use the existing Bun 1.4.2 binary and system Chrome.
4. DN-U4. Package a base-free shell while preserving the Exact route mount.
5. DN-U5. Provision only the pinned tools the JavaScript web build needs.
6. DN-U6. Start with system sans and mono until the U7 font pass.
7. DN-U7. Keep the inbox dominant and reserve teal and amber for state.
8. DN-U8. Use a left rail on wide screens and a bottom bar on narrow screens.
9. DN-U9. Keep detail metadata quieter than the item title.
10. DN-U10. Park and restore the ignored bundle while running the Rust gate.
11. DN-U11. Load bundled Latin1 IBM Plex through a local stylesheet.
12. DN-U12. Set raw and gzip budgets at twice the U7 measurement.
13. DN-U13. Use a temporary review workflow to seed real approvals and holds.
    The browser explicitly selects the normal coding workflow for New item.

## Deviations

The initial bootstrap stopped under the original registry restriction.
Amendment 1 authorized the frozen package install. The full Exact setup
attempted a Rustup self-update with a scoped tool directory and exited.
The setup wrapper runs the pinned Rustup steps without that self-update or
a browser download. The initial Rustup probe installed stable 1.99.1 in the
user toolchain store. The resumed setup otherwise uses the ignored Exact
checkout for its Rust and Bun stores.

The Rust gate initially failed the S1 embedded-placeholder assertion
because a built UI bundle was present. The unmodified gate passed with
that ignored output temporarily set aside. The UI bundle itself passed
the direct daemon scenario.

## Next steps

1. Review the UI branch and try the demo at normal phone width.
2. Forward the open G1–G5 API requests to the Rust agent.
3. Test production device pairing once S5 is available.

## Blocked and skipped

U0's original blocker is resolved. Its [historical record](UI_BLOCKED_U0.md)
is retained. Native targets, service workers, installable manifests and
notifications remain outside the web order.

## API requests and daemon baseline

The integration baseline was `origin/main` at `3e14841`. S1 and S2 were
present. S3–S5 were absent. All five [API requests](UI_API_REQUESTS.md)
remain open.

| Request | UI fallback |
| --- | --- |
| G1 | Uses the first summary line for title and the step ID for flow. |
| G2 | Omits age without a creation timestamp. |
| G3 | Joins held record IDs to the Board. |
| G4 | Shows verdicts without a steps list. |
| G5 | Renders records in batches of 200 and polls events with `since`. |

## Claims check

- `git show --stat e34da9b` verifies the first resume commit added G1–G5.
- `git show --stat checkpoint/ui-U0` verifies the pin, setup, mount and gate.
- `git show --stat checkpoint/ui-U1` verifies the request and sign-in shell.
- `git show --stat checkpoint/ui-U2` verifies Needs you and live polling.
- `git show --stat checkpoint/ui-U3` verifies decision and conflict handling.
- `git show --stat checkpoint/ui-U4` verifies Board and record detail.
- `git show --stat checkpoint/ui-U5` verifies the New item form.
- `git show --stat checkpoint/ui-U6` verifies the Devices screen.
- `git show --stat checkpoint/ui-U7` verifies local fonts and keyboard checks.
- `git show --stat checkpoint/ui-U8` verifies the integration and handoff files.
- `bash app/scripts/ui-verify.sh` verifies the UI gate total and bundle sizes.
- `bash app/scripts/probe-exact-network.sh` verifies the Exact transport fixture.
- `bash app/scripts/seed-demo.sh --check-direct` and
  `bash app/scripts/seed-demo.sh --check` verify the real owner flows and headers.
- `bash scripts/verify.sh` verifies the Rust gate with the ignored bundle
  temporarily outside the app directory.
