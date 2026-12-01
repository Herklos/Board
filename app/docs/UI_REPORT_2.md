# HBoard UI order 2 report

V1–V6 are complete on branch `ui/V6`. The UI work started on main at `7986124` and was rebased onto `2723f9d` for G3–G5. The six commits change files under `app/ui/`, `app/scripts/` and `app/docs/UI_*.md`. The Rust fix for testing with a built bundle is W3-1 on main.

## Commit timestamps

The author timestamps record the original commits. The committer timestamps reflect the rebase for V1–V3.

| Item | Commit | Authored UTC | Committed UTC |
| --- | --- | --- | --- |
| V1 | `5987450` | 2026-12-01T14:05:10Z | 2026-12-01T14:07:47Z |
| V2 | `747089a` | 2026-12-01T14:05:58Z | 2026-12-01T14:07:47Z |
| V3 | `2cb8f83` | 2026-12-01T14:07:41Z | 2026-12-01T14:07:47Z |
| V4 | `c877671` | 2026-12-01T14:12:29Z | 2026-12-01T14:12:29Z |
| V5 | `a425fd1` | 2026-12-01T14:12:29Z | 2026-12-01T14:12:29Z |
| V6 | This report’s commit | 2026-12-01T14:15:51Z | 2026-12-01T14:15:51Z |

## Claims and checks

| Item | Claim checked | Command |
| --- | --- | --- |
| V1 | Chrome paired through the daemon’s form, followed the redirect to `/app/`, read the real Board and Devices with the cookie, and showed sign-in after CLI revocation. A real daemon on `0.0.0.0` returned `403 pair_required` and no cookie when its file secret was submitted through this host’s tailnet IPv4 address. | Both `seed-demo.sh` modes |
| V2 | Chrome displayed a reason and a next step for `pair_required`, `source_not_allowed`, `device_expired`, `rate_limited` and `foreign_origin`. The rate-limit fixture sent `Retry-After: 12`. V1 also exercised the revoked-session message against the daemon. | `ui-verify.sh`, both `seed-demo.sh` modes |
| V3 | Chrome showed the record title, step name and age from real G1–G2 responses. It omitted the age for a workflow gate without a creation event. Removing the expanded fields and timestamp from the response exercised the summary, step ID and empty-age fallbacks. | Both `seed-demo.sh` modes |
| V4 | Chrome showed real hold titles and record steps, used the Board join when the hold expansion was absent, and rendered record details without the optional steps. Chrome followed real Board and event cursors, and the event check preserved the exclusive `since` filter. Mock Chrome checks covered **Show more** with paged and legacy Board replies. | Both `seed-demo.sh` modes, `ui-verify.sh` |
| V5 | The fish command blocks parse, and the built CLI exposes the documented daemon, pairing and device options. | Fish syntax and CLI help stages in the claims check |
| V6 | The Rust gate passed with `app/dist` built and `HBOARD_APP_DIR` unset. | `scripts/verify.sh` |

From the repository root, run the [claims check](../scripts/check-ui-order-2.sh) with the pinned Exact setup, the installed Chrome, fish, and a local tailnet IPv4 address.

```bash
bash app/scripts/check-ui-order-2.sh
```

The final run completed in this order.

1. `bash app/scripts/ui-verify.sh` printed `UI VERIFY OK 51 tests`.
2. `bash app/scripts/seed-demo.sh --check` passed against the real daemon through the proxy.
3. `bash app/scripts/seed-demo.sh --check-direct` passed against the daemon’s own app mount. Both runs used Chrome 158.0.8127.88.
4. `bash scripts/verify.sh` printed `VERIFY OK 623 tests (default 325 + failpoint 298)`.
5. Fish syntax and CLI help checks passed. The runner printed `UI ORDER 2 CLAIMS OK`.

## Owner phone check

The [phone guide](UI_PHONE_CHECK.md) covers the tailnet setup, QR, 360 CSS pixels, 200% zoom, revocation and log excerpts. The complete loopback-to-tailnet restart sequence, two-device connectivity, QR generation and camera scan, mobile-browser session behavior, touch and keyboard use, and the physical phone’s layout, zoom and revocation remain unverified. A tailnet hostname or HTTPS front end also remains unverified.
