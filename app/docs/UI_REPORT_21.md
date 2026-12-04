# UI-15: Needs you across projects (PL-56)

The Needs you home screen offers All projects when the daemon hosts multiple
projects. It renders project groups, section counts, daemon totals and slot
errors. The All projects selector shows the sum of the daemon totals. The
per-project approval and hold counts are unchanged.

## Badge

There is no separate nav badge. The All projects control is the badge:

- When All projects is selected and the aggregate loaded, the control reads
  `All projects {totalCount}`, where `totalCount` is the sum of the daemon
  `totals` fields.
- When All projects is not selected, the same control reads `All projects`
  with no number. The selected project's inbox keeps its own filter buttons
  (`All`, `Approvals`, `Holds`) counted from that project's approvals and
  holds only.

## Behaviour

The aggregate reads `/v1/needs-you/all` once per visible polling tick. A 404
switches to the selected project's inbox and shows a fallback notice. A
failed stuck-session read is shown as unavailable in the affected group's
counts. Per-project `counts` match the rows actually rendered after dropping
cross-project items; `null` stuck sessions stay `unavailable`. Approval and
hold links use the slot's project and open the existing per-project detail.
Question links open the owning project's inbox.

## Checks

| Check | Result |
| --- | --- |
| `bun test app/scripts` (via `ui-verify.sh`) | 62 pass |
| Exact contract tests (via `ui-verify.sh`) | 9 passed |
| `check-web.ts` (forms, inbox, a11y, hostile org, aggregate a11y) | passed; aggregate a11y at 160/320/768/1280 |
| `check-inbox-all.ts` mock (160/320/768/1280 + legacy 404) | passed |
| `check-inbox-all.ts --real many-projects` | passed (≥3 project groups) |
| `check-inbox-all.ts --real hostile-all` | passed; markup as plain text, no script/onerror nodes, no horizontal scroll at 160 |
| `check-inbox-all.ts --real degraded-all` | passed; `alpha: store_error` plus `Stuck sessions unavailable` on a healthy slot |
| `check-layout.ts many-projects` inbox-all at 160/320/768/1280 | passed; overflow and clipped text fail the screen |
| Full gate `bash app/scripts/ui-verify.sh` | UI VERIFY OK 92 tests |

### Real-daemon prints

```
{"world":"many-projects","seen":{"groups":11,"totals":"Approvals 2 · Holds 1 · Needs check 0 · Waiting spec rows 0 · Drift 0 · Questions 0 · Stuck sessions 0"}}
{"world":"hostile-all","seen":{"groups":3,"hasScriptText":true,"hasOnerrorText":true,"markupNodes":0,"scrollWidth":160,"viewport":160}}
{"world":"degraded-all","seen":{"groups":3,"storeError":"alpha: store_error","unavailable":"Approvals 1 · Holds 0 · Needs check 0 · Waiting spec rows 0 · Drift 0 · Questions 0 · Stuck sessions unavailable","totals":"Approvals 1 · Holds 0 · Needs check 0 · Waiting spec rows 0 · Drift 0 · Questions 0 · Stuck sessions 0"}}
```

Hostile-all showed project names `<script>canary</script>` and `<img onerror="x">` and hostile item titles as plain text inside the aggregate; zero `script`/`img[onerror]` nodes under `inbox-all`; viewport scrollWidth 160 at 160 px. Degraded-all rendered three groups, the corrupt `alpha` slot as `alpha: store_error`, and `Stuck sessions unavailable` on the healthy default slot while zeta still rendered.

No new daemon gaps for `UI_API_REQUESTS.md`.
