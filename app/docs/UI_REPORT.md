# HBoard UI report

## Done

| ID | Tests | Result |
| --- | ---: | --- |
| U0 | 8 in the UI gate | Go. Pinned Exact, built the static app and verified the strict-CSP mount. |
| U1 | 32 in the UI gate | Typed transport, route shell, login, project selection and fixtures. |
| U2 | 36 in the UI gate | Needs you list, filters, route selection and polling. |
| U3 | 39 in the UI gate | Approval and hold actions, conflict handling and status focus. |
| U4 | 42 in the UI gate | Read-only Board, record detail, mobile filter and paging. |
| U5 | 44 in the UI gate | New item form, validation and form-scoped idempotency. |
| U6 | 46 in the UI gate | Feature-detected Devices, revoke and temporary pairing. |
| U7 | 47 in the UI gate | Keyboard checks, 320px layout, local fonts and measured budgets. |
| U8 | — | Pending. |

## Evidence

Exact `ee29a95e6de578726b076038159089f1957ff538` with Bun 1.4.2.
Chrome 158.0.8127.88 loaded the packaged root and nested route with zero
CSP violations. The real-daemon proxy returned the required headers and
Chrome showed signed-out and signed-in states. Two packaged builds
matched byte for byte. `UI VERIFY OK 8 tests`. The current bundle is
462,992 bytes raw and 113,876 bytes gzip. See the [spike](UI_SPIKE.md)
for outputs and per-file sizes.

## Test matrix

U7 added a browser keyboard-order and narrow-layout scenario.

U6 added one expiry test and one browser Devices scenario with fake pairing data.

U5 added a request-body test and a browser form scenario.

U4 added two data projection tests and a browser Board scenario.

U3 added one decision request test and two browser scenarios for approval
conflicts and confirmed hold withdrawal.

U2 added one inbox projection test and three Chrome scenarios covering
phone-width and wide layouts, selection, retry, empty state and Live.

U1 ran 21 Bun tests, one Contract test and ten browser checks.
The latter covered six sign-in form scenarios. The gate checked 18
contrast pairs and scanned the app source for session storage.

The U0 gate covers one Contract screen test, three unit tests and four
mock-backed browser scenarios. The real daemon ran the session scenarios
once. A separate Exact app fixture proved header, form, JSON, error-body,
cookie and timeout behavior through Exact's TypeScript seam.

## Unverified

Real phones, 200% browser zoom, screen readers, second-device pairing and
tailnet behavior need verification. U8 repetitions were outside this checkpoint.

## Decisions

1. DN-U1. Use a separate Board checkout to avoid disrupting Rust work.
2. DN-U2. Set the Exact pin after a successful web build.
3. DN-U3. Use the existing Bun 1.4.2 binary and system Chrome.
4. DN-U4. Package a base-free shell with same-origin asset paths while
   preserving Exact's compiled mount and daemon headers.
5. DN-U5. Provision only the pinned tools needed by the JavaScript web build.

## Deviations

The Rust gate initially failed the S1 embedded-placeholder assertion
because the checkout contained a built UI bundle. The unmodified gate
passed after parking that ignored output and restoring it afterward.
The rebased U2 tree reported `VERIFY OK 516 tests (default 267 + failpoint 249)`.

The initial bootstrap stopped under the original registry restriction.
Amendment 1 authorized the frozen dependency install. The full Exact
setup command attempted a Rustup self-update with a scoped tool directory
and exited. The setup script provisions Exact's pinned Rust toolchains and
locked crates without that self-update or a browser download.

## Next steps

1. Build the read-only Board and record detail.
2. Implement New item and Devices.
3. Exercise the decision flow against a seeded daemon at U8.

## Blocked and skipped

The original U0 blocker is resolved. See [the bootstrap record](UI_BLOCKED_U0.md).

## API requests

[G1–G5](UI_API_REQUESTS.md) are open.

## Claims check

- `git show --stat e34da9b` verifies the first resume commit.
- `cat app/exact.pin` shows the pin used by setup and build.
- `bash app/scripts/ui-verify.sh` verifies the static app and gate total.
- `bash app/scripts/probe-exact-network.sh` verifies the transport fixture.
- `bash app/scripts/seed-demo.sh --check` verifies the real-daemon session
  and headers when `HBOARD_BIN` points to a built binary.
