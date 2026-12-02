# 01. Navigation, Settings and the New item button

Status: planned. Owner of the work: the UI agent, with small daemon routes from a Rust agent.

## Today

The app (`app/ui/app.contract`) shows a left column on wide screens and a stacked column on narrow ones. It holds the project selector, a navigation list (Needs you, Board, New item, Devices), and Sign out. Routes are `/`, `/needs/:id`, `/board`, `/board/:id`, `/new`, `/devices` and `/signin`.

## What the owner asked

- Merge or move some elements. Nothing is removed from the navigation.
- A Settings screen that holds Devices and other useful settings.
- New item becomes a call to action on the Board.

## Target navigation

| Entry | Where it shows | Notes |
| --- | --- | --- |
| Needs you | Primary | Unchanged. Home. |
| Board | Primary | Gains a primary button, New item, in its header. |
| Roadmap | Primary, when built | See plan 04. |
| Product | Primary, when built | See plan 05. |
| Agents | Primary, when built | See plan 02. |
| Settings | Primary, last | Replaces Devices as a top-level entry. |

Rules:

- **Project selector** stays at the top of the navigation. Roadmap, Product, Agents and the Board are all per project.
- **New item** is a button on the Board, always visible without scrolling, 44 px minimum. The `/new` route stays so a link still works. A successful filing returns to the Board with the new item highlighted.
- **Devices** moves to Settings. The old `/devices` route redirects to `/settings/devices` so bookmarks still work.
- **Sign out** moves into Settings under Account. Proposal, to be confirmed (open question 4). If kept in the navigation it must not take a prime slot.
- **Phone:** six entries do not fit a bottom bar. Proposed: a bar with Needs you, Board, Roadmap and More, where More lists Product, Agents and Settings. Wide screens show the full list. The UI agent proposes the final layout and proves it with the existing layout check at 160 to 1280 px. Every control stays at least 44 px.
- An entry whose feature is not available for the project (for example Roadmap before its kinds exist) is hidden, not greyed out, so the navigation never leads to an empty screen. A direct link to it shows a plain explanation.

## Settings

Route `/settings`, with sections as sub-routes. Phase 1 is read-only for anything that lives in `~/.hboard/daemon.yaml`, because that file is configuration as code and some keys need a restart.

| Section | Content | Editable in phase 1 |
| --- | --- | --- |
| Devices | What `/devices` shows today: paired devices, last seen, revoke, pair another | Yes, as today |
| Account | This device, sign out, sign out all other devices | Yes |
| Projects | Projects hosted by this daemon, each with its engine adapter and content adapters, and their health | No |
| Storage and backup | Adapter health, publish queue length, last mirror run per target, last verified backup (see plan 03) | Run now only |
| Timing and approvals | `approval_reminder_hours`, lease minutes, inactivity minutes, `max_leased_per_harness`, `device_idle_days`, with where each value comes from (file or default) | No |
| Network | `listen`, `public_url`, whether the daemon is reachable from other devices, the origin the phone must use | No |
| Notifications | Reserved for ntfy (decided on 2026-12-01, not built); shows "not configured" | No |
| Appearance | Light, dark or follow the system; text size; applies to this device only | Yes, stored on the device |
| About | Version, commit, schema, `app.source` (dist or placeholder), whether the running daemon is older than the binary, uptime | No |

Phase 2 makes a small allow-list of timing and notification keys editable from the app, stored in the engine database and overriding the file. Keys that change who can reach the daemon (`listen`, `public_url`, `listen_all_interfaces`, the secret) never become editable from the app: they stay in the file, with a restart, so a stolen session cannot widen access. This is open question 1.

Appearance is the HBoard app's own look. It is unrelated to the Theme of a product (plan 05).

## Daemon work

- `GET /v1/settings`: the effective configuration, each value with its source (default, file) and an `editable` flag. Owner credential only. Never returns the secret, token hashes or file paths outside `~/.hboard`.
- `GET /v1/about`: version, commit, schema version, app source, daemon start time, stale flag from the work-order-13 comparison.
- Phase 2: `PATCH /v1/settings` for the allow-list, with origin and peer checks, a validation code per key, and an event for each change.

## Acceptance

- Every old route still lands somewhere sensible (`/devices` redirects).
- The Board shows a New item button at 160, 320, 768 and 1280 px, reachable by keyboard in a sensible order, 44 px minimum.
- Settings sections render with real data in the `solo-day`, `overnight` and `hostile` fixture worlds, with no horizontal scroll at 160 px and no clipped text.
- The Devices checks that exist today (revoke confirmation, ephemeral pairing) pass from the new location.
- No setting shown as editable can change who can reach the daemon.
