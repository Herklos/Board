# Work order 27: pm_diff on planning approvals, proposed on pending documents, initial release workflow

The starting main tip was `880c20f` (UI-19 merge). The branch `wo-27` holds four commits: `8333817` (staged proposal read and `pm_diff`), `559964e` (`proposed` on documents), `ca8ba34` (the `release-initial` workflow), and the docs commit that adds this report. No migration was added, no tool, no dependency, and nothing was pushed. DN-106 records the choices.

## What changed

- A gate's proposal is captured when the gate opens and bound to its approval in `content_proposals`, which already existed. Approval time approves that captured revision. The record is no longer rebuilt from its later state at approval, so an edit after open cannot change what the owner approves. Without a capture, the approve path builds the revision as before.
- `GET /v1/needs-you` gives a planning approval a `pm_diff` field: a line diff of the captured proposal against the approved revision, or against empty content for a new item. The field is limited to 4096 bytes and ends with `[truncated: diff is N bytes, limit 4096]` when cut.
- `GET /v1/documents/{id}` gives `proposed {body, fields, revision_id}` while the document is pending or drifted and a gate for it is open.
- `examples/hboard/workflows/release-initial.yaml` is an owner-drafted initial release that enters review in `planned` state. `hboard init` embeds it through `build.rs`.

## Real daemon run

Run with a throwaway `HOME` and repo, the binary built from this worktree, default project, port 7878. The daemon was stopped afterward.

1. Epic, new item (`roadmap-change`). Challenger accepted the check step. `GET /v1/needs-you` showed:
   `pm_diff`: `+ body: First goal`, `+ acceptance: "Accepted"`, `+ goal: "First goal"`, `+ phase: ""`, `+ scope_in: "First goal"`, `+ scope_out: ""`, `+ size: "M"`, `+ links: []`. Every line is an addition.
2. Edit while the gate was open: `POST /v1/records/{id}/proposals` returned `proposal_pending`. The first lines of the diff were unchanged.
3. Approve (`POST /v1/approvals/{id}/decide` with `summary_hash`): record `approved`.
4. Proposed change to the approved epic: `pm_diff` showed `- body: First goal` / `+ body: Second goal`, `- goal: "First goal"` / `+ goal: "Second goal"`, `- scope_in`/`+ scope_in`, `- size: "M"` / `+ size: "L"`, all against the approved revision.
5. Initial release (`release-initial`): owner filed it, challenger accepted, `pm_diff` showed `+ state: "planned"` and `+ target_date: "2026-12-20"`. Approved, record `approved`.
6. Final gate of `release-run` from an owner draft: approved, fields `state: "released"`, `version: "1.1.0"`. That gate is a release planning gate, so it carries `pm_diff` too (observed present while pending).
7. Vision document (product kind, no `pm_diff`): first draft approved, `GET /v1/documents/{id}` `status: current`, no `proposed`. Owner edit to "Second vision.", critic accepted. While the gate was open the response had `status: pending`, `body: "First vision."`, and `proposed {body: "Second vision.", fields: {...}, revision_id: "rev-cba6c0c66372090d"}`. After approval: `status: current`, `body: "Second vision."`, no `proposed`.

Not in the run: the `drifted` status. No drift was produced, so the `proposed` drifted branch is untested.

## Tests and gate

- `cargo fmt --all -- --check`: passed.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed (exit 0).
- `cargo clippy --locked -p hboard --all-targets --features failpoints -- -D warnings`: passed (exit 0).
- `cargo test --locked --workspace --no-fail-fast`: 533 passed, 13 failed. Log at `/tmp/WO-27-gate-test2.log`. The 13 failures are environmental:
  - `n7_packaging`, 12 tests: the installer refuses to run as root (DN-87).
  - `w13_first_run::enroll_prints_bash_and_fish_and_launch_hides_the_token`, 1 test: `fish` is not installed on this machine.
- New tests, all passing: `pm_diff_binds_to_the_proposed_revision`, `pm_diff_for_new_item_is_against_empty`, `pm_diff_absent_for_other_approvals`, `pm_diff_is_bounded`, `initial_release_workflow_reaches_final_gate_from_owner_draft`, `init_writes_release_initial_workflow` (`crates/hboard/tests/wo27_proposals.rs`), and `proposed_present_only_when_pending_or_drifted` (`crates/hboard/tests/d1_product.rs`, pending and current only).
- `bash scripts/verify.sh`: exit 1 at its first step, `cargo test --workspace`, on the same 12 `n7_packaging` failures. Its later steps were not run: failpoint tests, dependency rules, `daemon --check`, and the shim probe.

## Decisions the order left open

- `pm_diff` is computed when the needs-you list is read. It is not stored.
- The diff is a line diff of body lines, sorted fields, and links. Unchanged lines are omitted. Above 250,000 line pairs the diff shows all removed lines and then all added lines.
- `doctor_warns_when_pm_kinds_have_no_drafter` (pl20_pm) builds a project with the releaser role removed. I added `examples/hboard/workflows/release-initial.yaml` to its list of release workflows to delete, next to `examples/hboard/workflows/release-prepare.yaml` and `examples/hboard/workflows/release-run.yaml`. Without it the bare project fails config validation.

## Not verified

- The `drifted` branch of `proposed`.
- `scripts/verify.sh` steps after the first: failpoint tests, dependency rules, `daemon --check`, and the shim probe.
- `n7_packaging` as a non-root user, and `w13_first_run` with `fish` installed.
- Disk: free space on `/` was 3883M after the test runs, below the runbook's 4000M floor. The second workspace test run rebuilt only the changed `pl20_pm` test binary and ran tests; no full build was started.
- The UI (`app/`) was not built or touched.

## For the owner to decide

- The order asked for a push to `main`. The runbook says not to push, so the branch `wo-27` stays local for the reviewer.
- The runbook gives the commit trailer `Co-Authored-By: Claude Sonnet 5.5`. The agent's runtime model is Haiku 5.5. I used the runbook's line, as the reviewer instructed; confirm which is wanted.
