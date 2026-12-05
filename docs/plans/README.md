# Plans: navigation, agents, project management, product documents, storage

Status: planning only. Nothing in this folder is built. Written on 2026-12-02 with the owner's answers to a scoping interview. Work order numbers, schema numbers and DN numbers below are proposals until an agent lands them; take the next free number at the time.

Files:

| File | What it covers |
| --- | --- |
| [01-navigation-and-settings.md](01-navigation-and-settings.md) | Settings screen, Devices moved into it, New item as a call to action on the Board, final navigation |
| [02-agents-view.md](02-agents-view.md) | A view of roles, connected sessions and enrolled machines, with descriptions |
| [03-storage-and-adapters.md](03-storage-and-adapters.md) | Everything stored through adapters (SQLite, Anytype, GitHub), routing by kind, the SQLite mirror for backup and restore |
| [04-project-management.md](04-project-management.md) | Roadmap, phases, epics, releases, milestones, dependencies, and a project-management agent trio that works like the dev trio |
| [05-product-documents.md](05-product-documents.md) | Vision, decisions, personas, design and theme, experience; a product agent trio; approved documents given to builders as canon |
| [06-tasks.md](06-tasks.md) | The task list: id, owner agent, dependencies, size, testable acceptance |
| [07-open-questions.md](07-open-questions.md) | What still needs the owner |
| [10-autonomous-work-loop.md](10-autonomous-work-loop.md) | A session keeps claiming and working items until the queue is empty, through the harness's own Stop hook, with limits and visibility |
| [11-session-adapters.md](11-session-adapters.md) | `attach` (the default, renamed) and `drive` through a separate owner-started runner; adapter contract; T3 Code as the first candidate; terms and billing; `/loop` and `/goal` recipes |
| [12-opencode-harness.md](12-opencode-harness.md) | `opencode serve` as a driven harness: lifecycle, permissions, billing guard, on-demand servers, tasks PL-88 to PL-95, gates and open questions |
| [13-domains.md](13-domains.md) | Three generic roles (manager, executor, validator) and work organised by domain: `domains.yaml`, effective permission, where a session's domain filter is set, the Domains screens, tasks PL-96 to PL-105 |
| [09-run-harnesses.md](09-run-harnesses.md) | (On hold.) Starting Claude Code, Codex and others from the CLI in interactive mode, what is safe with respect to the providers' terms, and what is refused |
| [08-multi-project-agents.md](08-multi-project-agents.md) | One agent identity across projects, a shared roles library, organization-level documents inherited by projects |

See also `docs/ROADMAP.md` for the order of work.

## Decisions taken on 2026-12-02

These come from the owner and are not reopened by the plans. An agent that lands one records it as a DN entry in `docs/DECISIONS.md`.

1. **Navigation stays.** Nothing is removed from navigation. Devices moves into Settings, and New item becomes a button on the Board.
2. **Storage is adapter-based as before.** Everything goes through adapters (SQLite, GitHub, Anytype and others). Routing is by kind of record. Engine state (claims, leases, steps, approvals, events) stays on a transactional adapter, SQLite today.
3. **Anytype is the first adapter after SQLite** for roadmap, release and product documents. GitHub follows.
4. **A mirror is added for backup and restore of the SQLite data**, because that makes sense (see plan 03).
5. **Levels above the Board task:** phases (now, next, later), releases (version, date, content), epics or features, milestones and dependencies, and others when needed.
6. **Documents in the first version:** vision and principles, decisions, personas, design and theme and experience.
7. **Roles are free per project, with defaults.** Two new default trios ship, shaped like the dev trio of planner, builder and reviewer: one for project management, one for product. The names below are proposals.
8. **Everything changes through approval, for PM and Product exactly as for dev.** A change to a roadmap item, a release or a product document is an item with a bar, claimed by a role, checked by an independent reviewer, and approved by the owner. No route changes approved content any other way. This includes the owner's own edits.
9. **Approved product documents are given to builders and reviewers** as relevant extracts, selected by deterministic code.
10. **Agent descriptions come from `.hboard/roles.yaml`.**
11. **Release management** includes release notes drafted from finished tasks and approved by the owner, and a release checklist that runs as a workflow with gates.
12. **Theme means design tokens with a preview**, exportable as JSON that builders apply in the product's repository.
13. **No "Save and approve" shortcut.** The owner's own edits take the whole flow.
14. **N6 is re-scoped** to a GitHub content adapter.
15. **A shared HTTP client dependency is allowed if an adapter needs it.**
16. **The proposed role names are accepted** as defaults.
17. **One agent identity can work in several projects**, with a role per project. A session still belongs to exactly one project.
18. **Both sharing and independence.** Roles and product documents can be shared across projects through a roles library and an organization project that others inherit from; a project that shares nothing behaves as today.

## Decisions taken on 2026-12-03

19. **The current way agents connect is named `attach` and stays the default.** Other session adapters are allowed, with `drive` adapters started only by a separate owner-run process, never by the daemon or the web app.
20. **T3 Code is studied as the first driving adapter instead of OpenCode.** It is built only after a spike (PL-80).
21. **`/loop` and `/goal` are documented as recipes in the shipped skills**, with no code (PL-77).

## The same process for dev, PM and product

The dev flow already exists: a record is filed with a bar, a builder claims the step, a reviewer from a different model family verifies, the owner approves in the web app. PM and product use the same engine and the same guarantees, with different roles and kinds.

| Concept | Dev (exists) | Project management (new) | Product (new) |
| --- | --- | --- | --- |
| What is changed | task, spec row | phase, epic, release, milestone | vision, decision, persona, design, experience |
| Drafting role | planner drafts, builder builds | `roadmapper` drafts, `releaser` assembles and runs release steps | `strategist` drafts, `designer` drafts design and experience |
| Independent reviewer | `reviewer`, `independent_of: builder` | `challenger`, independent of `roadmapper` and `releaser` | `critic`, independent of `strategist` and `designer` |
| Bar | criterion frozen at claim | criterion frozen at claim | criterion frozen at claim |
| Evidence | commit hash and test output | the revision, its diff, and deterministic checks (links resolve, dates, no cycles) | the revision, its diff, and deterministic checks (schema, references, contrast) |
| Human gate | `gate: human.approve` | same | same |
| Holds, reopen, withdraw | yes | yes | yes |
| Lease, sweeper, inactivity | yes | yes | yes |
| What becomes canon | accepted commit | the approved revision | the approved revision |

Names are proposals: `roadmapper`, `releaser`, `challenger` for PM; `strategist`, `designer`, `critic` for product. Roles stay free per project in `.hboard/roles.yaml`; the defaults only ship as examples and as `hboard init` content.

## How these plans are meant to be executed

- HBoard's own work goes through HBoard when the field test has passed. Until then the build agents follow the work-order process in the README.
- A task in `06-tasks.md` is done only with its acceptance test passing on the landing tree, plus the usual rows in `docs/CONFORMANCE.md` and `docs/TEST_MATRIX.md`.
- The UI agent never changes `crates/` and the Rust agents never change `app/`. A daemon change the UI needs is written down in `app/docs/UI_API_REQUESTS.md` first.
