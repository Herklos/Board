# HBoard UI order 3 report

V7-1 and V7-2 are complete on `ui/V7`. The branch started at `3db0967`, which includes W3-4a and W3-4b, and was rebased onto `9b793cc`.

## Commit timestamps

| Item | Commit | Authored UTC | Committed UTC |
| --- | --- | --- | --- |
| V7-1 | `e6c93c6` | 2026-12-01T15:17:58Z | 2026-12-01T15:25:07Z |
| V7-2 | This report’s commit | 2026-12-01T15:25:06Z | 2026-12-01T15:27:59Z |
| V7-3 | Waiting for W4-1 | | |

## Runnable claims check

From the repository root, run the [claims check](../scripts/check-ui-order-2.sh) with the pinned Exact setup and installed Chrome.

```bash
bash app/scripts/check-ui-order-2.sh
```

- **V7-1.** Both real-daemon seed modes checked the exact keys in the nested approval and hold records and the approval step. Fresh workflow gates and approvals requested through MCP had a stable `created_at` across reads. Chrome displayed the titles, step names and ages and exercised the fallbacks by removing optional fields from the response.
- **Field removed from the polled payload.** The UI previously parsed approval and hold titles from nested `record.fields_json` when `record.title` was unavailable. The UI now reads the documented `record.title`.
- **V7-2.** Both real wildcard checks ran on this host’s tailnet IPv4 address and required `403 pair_required` without a session cookie. Fish syntax and the CLI option checks ran. The UI suite includes a no-interface case. A separate replay supplied an empty interface list and removed fish from PATH. Both seed modes ended with `NOT RUN: no tailnet address`. The runner reported those two skips and `NOT RUN: fish missing` while the required stages and CLI option checks passed.
- **Rebased verification.** The UI gate passed 52 tests. Both real-daemon seed modes passed on a daemon built from the rebased tree. The Rust gate printed `VERIFY OK 624 tests (default 326 + failpoint 298)` with `app/dist` built.

## Stages waiting or unverified

- **V7-3 is waiting.** At the readiness check after the rebase, 2026-12-01T15:25:07Z, main was `9b793cc` and had neither W4-1 nor the README section “Pair a phone”. The single-daemon guide and the real-process loopback `hboard pair` check with a wildcard bind and `public_url` are pending.
- Physical phone pairing, QR scanning, the 360 px and 200% zoom walkthroughs, the on-screen keyboard, and revocation as seen on the phone remain unverified. See the [owner phone guide](UI_PHONE_CHECK.md).
