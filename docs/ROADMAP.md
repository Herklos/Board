# Roadmap

Status as of 2026-12-04 (`origin/main` at `06b7b59`, schema version 13). The specifications are in the [plans](plans/README.md) folder; the task list with ids and acceptance is [plans/06-tasks.md](plans/06-tasks.md). Locked items (N6, N9, N13) stay in [BACKLOG.md](BACKLOG.md). This file is rewritten whenever a wave lands.

## Done and on main

- Hardening, device pairing, the Exact web app under `/app/`, tests on real processes (work orders 2 to 12 and UI orders 4 to 7).
- Wave A: role titles, `GET /v1/agents`, `GET /v1/settings`, `GET /v1/about` (PL-01 to PL-03), Settings, Agents view and New item button (UI-10, PL-04 and PL-05).
- Wave B: content store, SQLite mirror and publish outbox, routing, drift detection, backup mirror (PL-10 to PL-15).
- Wave C: project-management kinds, links, guards, workflows, roadmap and release reads (PL-20 to PL-25); Roadmap and Releases screens (UI-11, PL-26).
- Wave D: product kinds, product workflow, design tokens, canon frozen at task claim (PL-30 to PL-34); Product and Theme screens (UI-11, PL-35 and PL-36 in part).
- Wave F, first half: one token for several projects, enroll across projects, shared roles library (PL-50 to PL-52).
- Wave H, most of it: `peek_work`, `wait_for_work`, `hboard hook stop|session-start`, loop settings and counters, the skills paragraph (PL-70, 71, 73, 74, 75).
- Backlog items N3 (questions, daemon side), N4 (oldest waiter first), N7 (user-level packaging; macOS runtime tested, Linux systemd runtime not started; the Linux build is fixed in `d601ce9`).
- Wave F, second half: organization-level documents that projects inherit, with doctor checks and a read API (WO-24, PL-53 and PL-54); Project-aware Settings and Agents (UI-13, PL-55).
- Wave H, the rest of it: `hboard enroll` writes the hook configuration for Claude Code and Codex (WO-25, PL-72); loop state and stuck sessions in Agents and Needs you (UI-12, PL-76). A failed stuck-session read is `null`, not `[]` (WO-31, DN-104). Doctor checks that the hook finds the running `hboard` on the PATH (WO-31) and no longer warns on enrolled harness files (WO-32, DN-105).
- WO-27: `pm_diff` on planning approvals, `proposed` on `GET /v1/documents/{id}`, the initial-release workflow `release-initial`; the proposal is captured when the gate opens, no migration (DN-106). WO-35 added the test for the `drifted` branch of `proposed`.
- WO-29: recipes for unattended roles in the six skills (DN-107) and `scripts/field-loop.sh` and `scripts/field-loop.fish`; the questions U1 to U5 in `docs/FIELD_TEST.md` are still unanswered until the owner runs them.
- Landing and questions: the landing proof on the exact tree (WO-30b, `docs/LANDING_TOOLS.md`, K8-land closed); the questions screen in Needs you (UI-14, merged, with its verification on the owner's machine); owner record detail with all four question states, cleaned pass-up notes and the asker role, migration 13 (WO-33, DN-109); the owner-only aggregate `GET /v1/needs-you/all` (WO-26, DN-110); the session adapter named `attach` in `GET /v1/agents` (PL-81, DN-111). A second answer to an answered question still returns 200 with the stored answer, because the app uses that to reload.
- Needs you across projects, app side (UI-15, PL-56): an All projects view with per-project counts, the daemon totals, visible failed slots, and links that open each item in its own project; an older daemon (404) falls back to the selected project. Checked in a browser at 160, 320, 768 and 1280 px, against real many-projects, hostile and degraded daemons. The degraded run used a real `store_error` slot; the `null` stuck-sessions slot was injected in the browser check, not produced by a failpoint daemon.
- UI follow-ups: the approval fingerprint is back and the credential scan names its patterns (UI-17); the real-daemon check follows W10-1, where reopen closes the hold (UI-18). `ui/merge-loop-org` and `ui/withdraw-timeout` were merged into `main` on 2026-12-03.

## In progress

- WO-28 (editable timing settings, PL-06): on branch `wo-28-timing`, settings store and `timing` in `GET /v1/settings` done, `PATCH` not yet. Not on `main`.
- WO-34 (the one-command rebuild script and its fish twin, service-aware `hboard restart` and `stop`, `hboard backup --all`): on branch `wo-34-rebuild`, restart and backup done, the script not yet pushed. Not on `main`.

## Next (prompts written, in order of value)

1. UI-16 (timing and approvals in the app), after WO-28 is on `main`; it also uses WO-27. A project migration, if WO-28 needs one, is 14.
2. WO-28 and WO-34 are running (above); their keys, six timing settings confirmed by the owner on 2026-12-03, are in `WO-28`.

## Known gaps, no order yet

- When the store read for a planning diff fails, `planning_pm_diff` returns no diff, so an unreadable diff looks like no diff (pinned by a test in WO-35, see `docs/archive/OVERNIGHT_REPORT_35.md`). The option is `pm_diff: null` for "could not read", like `stuck_sessions`. Same family as the next gap; the owner decides both.
- The other sections of `GET /v1/needs-you` (approvals, questions, holds, drift, needs_check, waiting_spec_rows) still turn a store error into an empty list, so the inbox looks empty. Only `stuck_sessions` reports it. Making them report it too is a change of contract and needs the owner's decision.

## Waiting on the owner

- The two-machine field test and its notes (they unlock N13), the real-phone check, the check of the work loop on a real harness (`docs/FIELD_TEST.md` item 12).
- Open questions in [plans/07-open-questions.md](plans/07-open-questions.md): 1 and 4 to 8, 11 to 35, and 36 to 43 for plan 11.
- Merging the next `ui/*` branches (UI-16 and later), and cleaning the remote branches (`ui/Z`, `ui/loop-state`, `ui/org-inheritance`, `ui/merge-loop-org`, `ui/withdraw-timeout`, `ui/stuck-unknown`, `ui/questions`, `ui/inbox-all`, the old `ui/U*` and `ui/V*`, and `wip/wo-30-landing-proof`, whose work is on `main`).
- A written go for anything that adds a dependency or changes a locked item.

## Also planned, on hold

- Wave I (plan 11): only PL-81 (the name `attach`) is approved. The goal is that nobody relaunches sessions by hand; the first step is the field test of the official features in PL-77 (background sessions, Desktop scheduled tasks, usage-limit auto-continue, `/loop`, `/goal`). The runner and the T3 Code adapter stay on hold until that shows what is missing.
- Wave G (plan 09, `hboard run`) is on hold.
- Anytype adapter (PL-16), GitHub content adapter (PL-17, re-scoped N6). The owner allows one shared HTTP client dependency if an adapter needs it.
- Notifications (PL-40), portfolio view (PL-41), a native S3-compatible backup target (PL-42), built-in encryption of backup sets (PL-43).

## Rules that do not change

- Every change to roadmap items, releases and product documents goes through an item with a bar, an independent reviewer and the owner's approval, like dev work.
- Engine state stays on a transactional adapter. External adapters hold approved content only.
- Nothing starts without a written go from the owner for items that add a dependency or change a locked item. The open questions are listed in [plans/07-open-questions.md](plans/07-open-questions.md).
