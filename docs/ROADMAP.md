# Roadmap

Status as of 2026-12-03 (`origin/main` at `279f440`, schema version 12). The specifications are in the [plans](plans/README.md) folder; the task list with ids and acceptance is [plans/06-tasks.md](plans/06-tasks.md). Locked items (N6, N9, N13) stay in [BACKLOG.md](BACKLOG.md). This file is rewritten whenever a wave lands.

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
- UI follow-ups: the approval fingerprint is back and the credential scan names its patterns (UI-17); the real-daemon check follows W10-1, where reopen closes the hold (UI-18). `ui/merge-loop-org` and `ui/withdraw-timeout` were merged into `main` on 2026-12-03.

## In progress

- UI-19: the app shows "Could not load stuck sessions." when the daemon sends `stuck_sessions: null`, and the forms and web checks stop matching "Item created." twice. Branch pushed by the UI agent; the owner merges it.

## Next (prompts written, in order of value)

Nothing below is on `main` yet. Prompts are in the outbox, one file per agent.

1. Needs you across projects (PL-56): WO-26 (daemon), then UI-15 (app).
2. Questions up a chain in the app (N3 UI): UI-14. The daemon side is done, nobody can answer from the interface.
3. The three UI-11 daemon gaps (PM diff on approvals, proposed design tokens, an initial-release workflow): WO-27. Editable timing settings with an allow-list (PL-06): WO-28, once the owner confirms the six keys (open question 1). UI-16 uses both.
4. Recipes for keeping roles alive without a person (PL-77): WO-29, then PL-81 (the name `attach`). Both need `docs/plans/11-session-adapters.md` on `main`.
5. Landing proof on the exact tree (N5, K8-land): WO-30, low priority.

## Known gaps, no order yet

- The other sections of `GET /v1/needs-you` (approvals, questions, holds, drift, needs_check, waiting_spec_rows) still turn a store error into an empty list, so the inbox looks empty. Only `stuck_sessions` reports it. Making them report it too is a change of contract and needs the owner's decision.

## Waiting on the owner

- The two-machine field test and its notes (they unlock N13), the real-phone check, the check of the work loop on a real harness (`docs/FIELD_TEST.md` item 12).
- Open questions in [plans/07-open-questions.md](plans/07-open-questions.md): 1 and 4 to 8, 11 to 35, and 36 to 43 for plan 11.
- Merging the next `ui/*` branches (UI-19 and later), and cleaning the remote branches (`ui/Z`, `ui/loop-state`, `ui/org-inheritance`, the old `ui/U*` and `ui/V*`, and `wip/*`, after checking what they hold).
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
