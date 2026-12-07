# MCP tool reference

## `submit`

Send `session_id`, `step_id`, and `evidence` as the current lease holder.
Include `commit` with the exact commit hash when the step goes to independent
verification. In a pinned workflow, this is determined by the next entry: it
must be a step whose role declares `independent_of`. Legacy runs without a
pinned workflow also go to verification and require a commit.

If `commit` is missing, empty, or whitespace-only on such a step, `submit`
returns `no_commit`. The `rule` explains the requirement and `next` tells the
holder to retry `submit` with `commit` set to the exact commit hash. The step
stays leased to the same holder.

Steps that advance without verification may omit `commit`. For example,
`planner.draft_phase` and `planner.decompose` in `roadmap-planning` do not
require it; `planner.draft_spec` in `spec-change` does because
`reviewer.critique` immediately follows it.

`join.granted_tools` includes `submit` for every role. A submission still
requires a leased step held by the session and must satisfy the item and domain
grants. An uncited filed record without a source has an empty `links_json` array.

The OpenCode runner permits `hboard_submit` for every role. Generated Codex
profiles expose `submit` only for roles with a `write` grant. The daemon still
requires the current lease to submit.
