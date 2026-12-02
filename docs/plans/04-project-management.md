# 04. Project management: roadmap, epics, releases, milestones

Status: planned. Rust agents for kinds, workflows, guards and routes. UI agent for the Roadmap and Releases views.

## Requirement

A level above the Board task. The project-management work happens before Board items exist: deciding what the project will do and when, then handing a scoped epic to the planner, who turns it into tasks and spec rows. Everything here changes the way dev work changes: by an item with a bar, a drafting role, an independent reviewer and the owner's approval. There is no other path, including for the owner's own edits.

## Today

- Kind `roadmap_phase` exists, with workflows `roadmap-planning` and `roadmap-review`, filed and read by the planner of team `product`. Kind `decision` is read and written by the planner. Teams today: `product` (planner, reviewer) and `implementation` (builder, reviewer).
- The app has no Roadmap view. The Board shows tasks and spec rows.
- Before building, an agent must check the existing workflows and kinds in the project's `.hboard/` and the shipped examples, and extend `roadmap_phase` rather than add a second kind for phases.

## Kinds

All are generic records (`kind`, `status`, `fields_json`, `links_json`), so no new governance table is needed. Body and fields are content (plan 03): approved revisions are published to the routed adapter.

| Kind | Meaning | Main fields |
| --- | --- | --- |
| `phase` (today `roadmap_phase`) | A horizon: now, next, later | `horizon`, `goal`, `exit_criteria`, `order` |
| `epic` | A feature or outcome that is split into tasks | `goal`, `scope_in`, `scope_out`, `acceptance`, `size` (S, M, L), `phase` |
| `release` | A version with a date and a content list | `version`, `target_date`, `state`, `notes_ref`, `checklist_ref` |
| `milestone` | A dated or conditional checkpoint | `date_or_condition`, `owner_note` |
| `risk` | Something that may break the plan | `likelihood`, `impact`, `mitigation` |
| `idea` | An unscheduled candidate, before it is an epic | `pitch`, `source` |

`risk` and `idea` are the "and others if needed" of the owner's answer. They ship in the first release only if the work order has room; `phase`, `epic`, `release` and `milestone` are the required four. A project can define more kinds in its own configuration.

`state` of a release: `planned`, `in_progress`, `frozen`, `released`, `cancelled`. Only the release workflow moves it (below), never a free edit.

## Links

Relations are typed. Proposed vocabulary, validated by a guard (unknown types are refused):

| Link | From to | Meaning |
| --- | --- | --- |
| `part_of` | epic to phase, task to epic | Belongs to |
| `depends_on` | any planning kind to any | Cannot start or finish before |
| `blocks` | inverse of `depends_on`, derived, not stored | Shown in the UI |
| `targets` | epic to release | Planned for that release |
| `ships_in` | task to release | Done work that went out in it |
| `informs` | decision or document to epic | Explains why |

Cycles in `depends_on` are refused by a deterministic check. A link to an id that does not exist is refused. Links to Board tasks use the same record ids as today.

## Roles: the PM trio

Proposed names, free per project in `.hboard/roles.yaml` (decision 7):

| Role | Does | Reads | Writes | Independence |
| --- | --- | --- | --- | --- |
| `roadmapper` | Drafts and revises phases, epics, milestones, risks and ideas; decomposes an epic into a brief for the planner | roadmap kinds, decisions, product canon, finished-task summaries | proposed revisions of roadmap kinds | none |
| `releaser` | Assembles a release: content list from finished tasks, release notes draft, checklist runs | roadmap kinds, done tasks and their evidence, git tags | proposed revisions of `release`, notes drafts | none |
| `challenger` | Reviews every PM revision against its frozen bar | everything PM can read, plus the diff | verdicts only | `independent_of: roadmapper, releaser`, different model family as for dev |

The owner holds the human gate. As for dev, the reviewer cannot write content and the drafter cannot give verdicts.

## Workflows

All use the existing step grammar (`step`, `gate: human.approve` with `then: {status: approved}`, `file`, `on_reject`, `max_loops`, `on_exhausted`, `requires`). Names are proposals.

**`roadmap-change`** (any change to a phase, epic, milestone, risk or idea; a new item is a change from nothing):
1. `draft`: the `roadmapper` writes a proposed revision. The bar is frozen when the step is claimed: what must be true for this change to be good (for example "every epic in phase now has acceptance text and a size, no unresolved dependency").
2. `check`: deterministic guards run: links resolve, no dependency cycle, dates ordered, one `now` phase at most per the project's rule, required fields present.
3. `review`: the `challenger` verifies against the frozen bar; on reject the item loops to `draft` up to `max_loops`, then `on_exhausted` holds it for the owner.
4. `approve`: `gate: human.approve`. The owner sees the diff, the evidence and the verdict.
5. On approval the approved revision becomes current and a publish job is queued (plan 03).

**Owner-authored edits.** The owner may type a change in the app. It is stored as a proposed revision that enters the flow after `draft` (the owner is the drafter), still gets `check` and `review`, and still needs the `approve` gate. There is no "Save and approve" shortcut: the owner decided on 2026-12-02 that owner edits go through the same flow. Nothing is overwritten in place.

**`release-prepare`**: `draft` (content list from tasks linked `ships_in` or epics `targets` the release, plus notes draft), `check` (every listed task is done and accepted; no open blocker; notes mention every user-visible change), `review`, `approve`. The release moves from `planned` to `frozen`.

**`release-run`**: the release checklist as a workflow with gates, as the owner asked. Steps come from a checklist template in the project (version bump, changelog, tag, build, publish, announce). Steps that an agent can do are claimed like any task step and verified with evidence; steps that only a person can do use `gate: human.approve`. The last gate moves the release to `released`. HBoard does not itself push tags or publish packages; the steps hold the evidence (a commit hash, a tag name, a URL) that a person or a build agent supplies.

**Release notes.** Drafted by the `releaser` from finished tasks, grouped by epic, from the evidence the tasks already carry. The notes are a revision of the release, so they follow `roadmap-change` rules and publish through the adapter (to Anytype, to a GitHub release body later).

## Guards (new, deterministic)

Added to the fixed `requires` list, each with a conformance row and an error code:

| Guard | True when |
| --- | --- |
| `links_resolve` | Every link target exists |
| `no_dependency_cycle` | `depends_on` has no cycle |
| `dates_ordered` | Milestone and release dates respect dependencies |
| `epic_has_acceptance` | `acceptance` is present and non-empty |
| `release_content_done` | Every task listed in the release is done and accepted |

## How PM work feeds the Board

1. An epic reaches status `approved` in a phase `now`.
2. The `roadmapper` writes a decomposition brief (a proposed revision of the epic, so it is reviewed and approved too).
3. The brief is the input of the existing planner flow: the planner files tasks and spec rows with bars. Tasks carry `part_of: epic`.
4. When a task is accepted it appears in the epic's progress. The epic is `done` only when every task under it is done, by a guard, not by an edit.

Nothing creates Board tasks without an approved epic. This is the "project management agent works before Board items are created" requirement.

## App (UI agent, after the API requests are filed)

- A **Roadmap** view: three columns for now, next, later; epics as cards with size, progress and blockers; filter by release. Read-first. A change opens a proposal form that files an item and shows it in Needs you.
- A **Releases** list and a release page: content, notes draft, checklist progress, state.
- A **Milestones and dependencies** strip or list. A graph is optional and not in the first version.
- Needs you shows PM approvals with the diff of the revision, not only the final text.
- Navigation: Roadmap becomes an item of the left column (plan 01), and on a phone a tab as planned there.

New API (read first): `GET /v1/roadmap`, `GET /v1/releases`, `GET /v1/releases/:id`, `GET /v1/documents/:id/revisions` shared with plan 05. Proposals reuse the existing item-filing route with the new kinds.

## Acceptance

- A project with the PM kinds and no PM roles configured still starts; PM items simply have no drafter. `hboard doctor` says so.
- A cycle in `depends_on`, a dangling link and an epic with no acceptance are each refused with their error code, before any reviewer is asked.
- A `roadmapper` cannot give a verdict and the `challenger` cannot write a revision. The reviewer of the same model family as the drafter is refused, as for dev.
- An owner edit never changes approved content until it is approved: the approved revision is unchanged while the proposal is pending, and restoring the previous revision is itself a proposal.
- Approving a release that lists an unfinished task is impossible (guard).
- A decomposition brief produces planner input and no task exists before the epic is approved.
- Adapter outage at approval time: the approval stands and the publish job completes later (plan 03).
