# Roadmap

The order of work, written on 2026-12-02. Nothing below the first section is started. The specifications are in the [plans](plans/README.md) folder; the task list with ids and acceptance is [plans/06-tasks.md](plans/06-tasks.md). The older locked items (N3, N6, N7, N9, N13) stay in the backlog.

## Now: finish and prove what exists

1. Work orders 13, 14 and 15 and UI order 9, pending with the build agents.
2. The first real two-machine run from the field-test checklist, with notes returned for N13.

## Next: settings, agents, storage foundation

Run in parallel.

- Wave A (plans 01 and 02): Settings, Devices moved into it, New item as a button on the Board, Agents view with descriptions from the roles file.
- Wave F, first half (plan 08): one agent identity across projects, enroll for several projects, the shared roles library. Independent of storage.
- Wave B (plan 03): the content store, the SQLite content mirror and publish outbox, routing, drift detection, and the backup mirror with restore. This is the critical path for everything after it.

## Then: project management and product documents

Independent of each other once the SQLite content store lands.

- Wave C (plan 04): phases, epics, releases, milestones, dependencies, the project-management agent trio, release notes and the release checklist workflow, the Roadmap and Releases views.
- Wave D (plan 05): vision, decisions, personas, design and theme with tokens and preview, experience, the product agent trio, canon given to builders and reviewers.
- Wave F, second half (plan 08): organization-level documents that projects inherit, Needs you across projects.

## Also planned: the autonomous work loop

- Wave H (plan 10): sessions keep claiming and working items until the queue is empty, through the harness's Stop hook, with limits. PL-70, 71, 73, 74 and 75 are independent of work order 13; PL-72 (enroll writes the hooks) waits for it.
- Wave G (plan 09, `hboard run`) is on hold.

## Later

- Anytype adapter (experimental first), then the GitHub content adapter. The owner allows one shared HTTP client dependency if needed and agreed to re-scope N6 to a content adapter.
- Notifications, a portfolio view across projects, a native S3-compatible backup target, built-in encryption of backup sets.

## Rules that do not change

- Every change to roadmap items, releases and product documents goes through an item with a bar, an independent reviewer and the owner's approval, like dev work.
- Engine state stays on a transactional adapter. External adapters hold approved content only.
- Nothing starts without a written go from the owner for items that add a dependency or change a locked item. The open questions are listed in [plans/07-open-questions.md](plans/07-open-questions.md).
