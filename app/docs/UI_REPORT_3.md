# HBoard UI order 3 report

V7-1 through V7-3 are complete. The local `ui/V7` branch started at `3db0967`, which includes W3-4a and W3-4b. It was rebased onto `250a007` after W4-1 and W4-2 landed. The rebased work is published as `ui/V7-3` so the earlier remote branch and checkpoint tags retain their history.

## Commit timestamps

| Item | Commit | Authored UTC | Committed UTC |
| --- | --- | --- | --- |
| V7-1 | `cdf5001` | 2026-12-01T15:17:58Z | 2026-12-01T16:14:08Z |
| V7-2 | `c001430` | 2026-12-01T15:25:06Z | 2026-12-01T16:14:08Z |
| V7-3 | `ba304a4` | 2026-12-01T16:18:12Z | 2026-12-01T16:18:12Z |

## Runnable claims check

From the repository root, run the [claims check](../scripts/check-ui-order-2.sh) with the pinned Exact setup and installed Chrome.

```bash
bash app/scripts/check-ui-order-2.sh
```

- **V7-1.** Both real-daemon seed modes checked the exact keys in the nested approval and hold records and the approval step. Fresh workflow gates and approvals requested through MCP had a stable `created_at` across reads. Chrome displayed the titles, step names and ages and exercised the fallbacks by removing optional fields from the response.
- **Field removed from the polled payload.** The UI previously parsed approval and hold titles from nested `record.fields_json` when `record.title` was unavailable. The UI now reads the documented `record.title`.
- **V7-2.** Both real wildcard checks ran on this host’s tailnet IPv4 address and required `403 pair_required` without a session cookie. Fish syntax and the CLI option checks ran. The UI suite includes a no-interface case. A separate replay supplied an empty interface list and removed fish from PATH. Both seed modes ended with `NOT RUN: no tailnet address`. The runner reported those two skips and `NOT RUN: fish missing` while the required stages and CLI option checks passed.
- **V7-3.** In both seed modes, an actual daemon bound to `0.0.0.0` with `listen_all_interfaces: true` and a configured `public_url`. The real CLI called `hboard pair` over loopback and printed a link with the configured public origin. The test redeemed the code over loopback with that origin header and required a redirect to `/app/` and an HBoard session cookie. The fixture uses a reserved `.test` hostname and needs no tailnet interface or DNS lookup. In the no-tailnet replay, this pairing check passed in both modes before the non-loopback login checks reported their skips.
- **Rebased verification.** The UI gate passed 52 tests. Both real-daemon seed modes and the fish syntax and CLI option checks passed. The Rust gate printed `VERIFY OK 637 tests (default 334 + failpoint 303)` with `app/dist` built. It includes the schema 7 migration, backup preservation and doctor reporting tests.

## Unverified on a physical phone

Physical phone pairing, QR scanning, two-device tailnet connectivity, mobile-browser session behavior, the 360 px and 200% zoom walkthroughs, the on-screen keyboard, and revocation as seen on the phone remain unverified. A tailnet hostname or HTTPS front end also remains unverified. See the [owner phone guide](UI_PHONE_CHECK.md).

## V8-1 phone checklist

W5-5 landed in `ffac0a6`. The [phone guide](UI_PHONE_CHECK.md) now checks that typing the daemon’s bare address opens `/app/` and that `/legacy` shows the server-rendered board after sign-in.

The local HTTP test suites `s1_app` and `b4_ui_journey` passed. They covered the root redirect, the sign-in requirement on `/legacy`, and the authenticated server-rendered board. Both checks on a physical phone remain unverified.
