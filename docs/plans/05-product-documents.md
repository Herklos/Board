# 05. Product documents: vision, decisions, personas, design, experience

Status: planned. Rust agents for kinds, workflows, canon selection and token checks. UI agent for the Product views and the theme preview.

## Requirement

A place where the product's intent lives, managed in the app and worked on by product agents, and given to builders and reviewers so that code follows it. Every change goes through approval exactly as dev work does (decision 8). The owner chose these documents for the first version: vision and principles, decisions, personas, design and theme and experience.

## Today

- Kind `decision` exists and is written by the planner. There is no document model for vision, personas or design, and builders get no product context except what the planner puts in a task's body.
- Team `product` has `planner` and `reviewer`. This plan adds a product trio next to them without removing them; the planner keeps filing tasks.

## Kinds

Generic records, content published through the routed adapter (plan 03).

| Kind | Meaning | Main fields |
| --- | --- | --- |
| `vision` | Vision, mission, principles, non-goals | `statement`, `principles[]`, `non_goals[]` |
| `decision` (exists) | A decision with context, options and consequences | `context`, `decision`, `consequences`, `status` (proposed, accepted, superseded), `supersedes` |
| `persona` | A user type | `name`, `goals`, `frustrations`, `context`, `priority` |
| `design` | Design language and tokens | `tokens` (see below), `principles`, `components_notes` |
| `experience` | Key journeys and states | `journey`, `steps[]`, `states` (empty, error, loading), `copy_rules` |

A document has a stable `doc_id`, immutable revisions and a `current_revision`. A decision is never edited in place once accepted: a change is a new decision that `supersedes` the old one, and the old one stays readable.

## Roles: the product trio

Proposed names; free per project:

| Role | Does | Writes | Independence |
| --- | --- | --- | --- |
| `strategist` | Drafts vision, principles, decisions and personas; proposes a decision when a task or an epic reveals a choice | proposed revisions of `vision`, `decision`, `persona` | none |
| `designer` | Drafts design tokens and experience documents, produces the preview data | proposed revisions of `design`, `experience` | none |
| `critic` | Reviews every product revision against its frozen bar: consistency with canon, contradictions, missing cases | verdicts only | `independent_of: strategist, designer`, different model family |

Same guarantees as dev: bar frozen at claim, reviewer cannot write, owner holds the gate, holds, withdrawals, leases and sweepers apply.

## Workflow

**`product-change`** is the same shape as `roadmap-change` in plan 04, with different checks:

1. `draft` by the `strategist` or `designer`; bar frozen at claim.
2. `check` (deterministic): schema valid; references resolve (a decision cites an existing decision or epic); for a `design` revision, every token parses, contrast between each declared foreground and background pair meets the project's chosen ratio (WCAG AA 4.5 for text is the proposed default, to be confirmed by the owner), and no token is removed that a component note still cites.
3. `review` by the `critic`; reject loops back up to `max_loops`, then holds for the owner.
4. `approve`: owner's `gate: human.approve` with the diff.
5. On approval the revision becomes current and is queued for publication.

Owner edits follow the same rule as in plan 04: a proposed revision that enters after the draft step, never an in-place overwrite.

## Canon: how builders and reviewers receive product context

Goal: code follows the vision, the personas, the design and the accepted decisions, with no agent searching an external tool at run time.

Rules:

1. **Source.** Canon is built only from approved revisions held in the engine store's content mirror (plan 03), never from the external adapter. A `drifted` document is excluded and flagged.
2. **Selection is deterministic code, not an agent.** For a task or an epic, the engine selects extracts by fixed rules: documents linked from the item (`informs`, `part_of`), then the vision's principles and non-goals if the project marks them always-on, then personas named in the item, then accepted decisions that cite the same epic or tag. Extracts are cut at section boundaries, not at a character count.
3. **Budget.** A project setting limits the canon block (default proposed: 4,000 tokens). When the selected extracts exceed it, the engine drops by priority (linked first, always-on next, others last) and records what was dropped, so the reviewer sees that the context was truncated.
4. **Frozen with the bar.** The ids and digests of the canon extracts used are recorded with the task when its bar is frozen at claim. The reviewer receives the same extracts. A later approval of a new revision does not change a claimed task unless the owner reopens it.
5. **Visible.** The task page shows "Canon used" with document, revision and extract. An agent's report that it followed canon is not evidence; the reviewer checks against the recorded extracts.
6. **Read only.** A builder cannot write product documents. If a task reveals a missing or conflicting decision, the builder files a note that the planner or the `strategist` picks up as a `product-change`. Builders and reviewers never get write access to canon.

Roles gain a `reads` entry for product kinds; the role file stays the one place for access.

## Design tokens and preview

The owner chose design tokens with a preview.

- `tokens` is structured data: color (with roles such as background, surface, text, accent, danger), type scale, spacing, radius, elevation, motion durations. Light and dark are two sets of the same names.
- The format is a small HBoard schema first. Export to the W3C Design Tokens Community Group JSON format and to CSS custom properties is proposed; the format status and field names must be verified against the current published specification before the agent commits to it.
- **Preview** is a page in the app that renders swatches, the type scale, spacing and a few sample components (button, input, card, list row, banner) from the tokens of a revision, including a pending one, next to the current one. It runs entirely on the client from the token JSON. It is a preview, not the product.
- **Applying tokens** to the product is a normal task: the planner files a task that cites the approved `design` revision, the builder changes the product's repository, the reviewer verifies it. HBoard does not edit the product's code itself. The export is a file the builder takes as input.
- Checks that the daemon can do without rendering: parseable values, contrast pairs, missing dark counterpart, a token referenced by a component note that no longer exists.

## App (UI agent, after the API requests are filed)

- **Product** area with five lists (Vision, Decisions, Personas, Design, Experience), each with the current approved revision, its history, and pending proposals.
- A document page: rendered text, revision history with diffs, status (current, pending, drifted, superseded), "Propose a change" which opens a form and files an item.
- **Theme** page with the preview and the diff between the current and a proposed token set.
- Needs you shows product approvals with the diff and the critic's verdict.
- Navigation per plan 01: Product as a left-column item; on a phone under More.

New read API: `GET /v1/documents?kind=`, `GET /v1/documents/:id`, `GET /v1/documents/:id/revisions`, `GET /v1/canon/preview?task=` (shows exactly what a builder would receive, for the owner and for tests).

## Acceptance

- A builder claim for a task linked to a persona and an accepted decision records those extracts and their digests with the frozen bar; the reviewer receives identical extracts; the same task claimed again after a new approval still uses the recorded ones unless reopened.
- Selection is reproducible: same inputs, same bytes. A property test shuffles document insertion order and gets the same canon.
- A `drifted` or unapproved revision never appears in canon. A superseded decision does not either, except as the "supersedes" reference.
- A token set with a failing contrast pair is refused at `check` with its code before the critic is asked.
- A builder token cannot write any product kind (negative test on the route and on MCP).
- Truncation by the budget is recorded and shown.
- With no product documents at all, builders receive no canon block and nothing changes for existing projects.

## Several projects

A project can inherit approved documents from another project (an organization project) and override them by its own approved document. Inherited extracts are copied into the claiming project as snapshots when the bar is frozen. See [08-multi-project-agents.md](08-multi-project-agents.md).
