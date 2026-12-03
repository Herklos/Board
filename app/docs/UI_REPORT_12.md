# UI-12 · Session loop state and stuck sessions

Branch `ui/loop-state`, based on `origin/main` at `95c21e1`. All changes are under `app/`.

## Behavior

Agents shows the loop state and counters below the existing health line. Waiting uses elapsed seconds from `idle_used_secs`. A stopped session with `no_progress` uses the existing red status colors. Future stop reasons appear as text. A missing or malformed loop shows “Loop state unavailable.”

Needs you appends a read-only Stuck sessions section when valid rows are present. Each card shows the identity, role, harness, machine, elapsed age, step, record link and evidence. The inbox’s All, Approvals and Holds counters count the filtered approval and hold list, so the separate stuck section leaves those counts unchanged. Main exposes `questions` in the API and the existing app has no Questions section. The new section follows the existing inbox sections.

The daemon states are `working`, `waiting` and `stopped`. The hook writes an empty reason on continuation. The stop reason strings in the engine are `queue_empty`, `task_limit`, `no_progress`, `idle_expired` and `daemon_down_never_recorded`. The last is fail-open and cannot be persisted when the daemon is unavailable. The UI also recognizes the proposed `daemon_down` spelling. No timing fields were requested because elapsed wait meets the requirement.

## Daemon evidence

Before editing, `cargo build -q` built the daemon at `95c21e1`. The first demo launcher attempt required a built UI bundle. A temporary daemon with the example project and embedded app then returned HTTP 200 on `GET /v1/agents?project=default`. The pre-change seeder opened two fixture sessions before its file operation failed in that manual setup. Both sessions returned this projection:

```json
{"health":"active","loop":{"continues":0,"idle_used_secs":0,"reason":"","state":"working","tasks":0}}
```

The same daemon's `GET /v1/needs-you` returned approvals, needs_check, holds, waiting_spec_rows, drift and questions. A final fetch still found no `docs/LOOP_UI_CONTRACT.md` at `95c21e1`. The stuck-section fixtures therefore use the Round 3 proposed payload. The live daemon verified the key-absent case. The mock verified populated, empty and missing lists.

## Verification

- `bash app/scripts/ui-verify.sh` reported `UI VERIFY OK 70 tests`, with 6 Contract tests and 43 Bun tests passing. The gate includes source-storage checks, contrast, bundle URLs, browser smoke and keyboard order.
- `bash app/scripts/e2e-ui.sh world <world>` and `bash app/scripts/e2e-ui.sh agents <world>` passed against the real daemon for solo-day, hostile and degraded. Degraded got real HTTP 200 for Agents before the browser-injected 404. The owner-only route probes verified 403 `wrong_credential` for role bearers and checked response and DOM credential canaries. A grep of the pre-change Agents capture checked credential field names, bearer-shaped values and the exact UI secret.
- `bash app/scripts/e2e-ui.sh layout <world> 0 agents --assert-width` passed against the real daemon in solo-day, hostile and degraded. The hostile and multilingual fixtures now preserve example roles referenced by teams and workflows when overriding fixture copy.
- `bash app/scripts/e2e-ui.sh loop` passed for overnight and hostile, checking all four representative loop labels, counter copy, the stuck heading, link focus, absence of action buttons, literal hostile evidence and viewport width. The mock also serves the four states and a stuck item in crowded.
- `bash app/scripts/e2e-ui.sh layout hostile <width> inbox --assert-width --mock-loop` passed at the widths below. This used the real app and daemon with an intercepted inbox response for the proposed stuck item. The layout outputs reported zero clipped text, insufficient contrast findings and browser errors in those four runs.
- `bash app/scripts/e2e-ui.sh lifecycle` passed pairing, reload, sign-out, revocation and restart checks. The optional expiry wait was outside this run.

- `bash app/scripts/seed-demo.sh --check` seeded three pending approvals and two holds and passed the real approval and hold projection checks. Its withdrawal step timed out waiting for “Withdraw item” after reopening a hold. The same timeout reproduced with the unmodified `95c21e1` app bundle and the same daemon.

| Width | Observed state |
| --- | --- |
| 160 px | Session copy and hostile evidence wrap within the narrow column. Inbox scroll width was 160 px. |
| 320 px | Loop and health remain separate, and the record link is focusable. Inbox scroll width was 320 px. |
| 768 px | Session counters and the stuck card fit the tablet viewport. Inbox scroll width was 768 px. |
| 1280 px | Stuck sessions stays in the inbox list beside the detail area. Inbox scroll width was 1280 px. |
