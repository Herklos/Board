# Work order 20: project-management kinds, links, guards, and reads

PL-20 through PL-25. Rebased onto origin/main `faafc7d`, which includes work order 19 at `05d3148` and work order 22 (the work loop). DN-53 through DN-58, DN-80 through DN-85, and DN-92 were kept. This order appends DN-59 through DN-66 after DN-85. DN-52, DN-79, DN-80 through DN-85, DN-91, and DN-92 were not reused. DN-67 and DN-68 are unused.

`independent_of` stays one role. The stored phase kind stays `roadmap_phase`. This order adds no migration. Schema remains 11 because work order 22 registered migration 11 (session_loops). Migrations 8, 9, 10, and 11 are unchanged.

## Decisions

DN-59 through DN-66 are appended after DN-85. DN-80 through DN-85 stay where work order 22 wrote them. DN-92 stays above that block.

- DN-59: `phase` extends `roadmap_phase`. The stored kind stays `roadmap_phase`. An input kind `phase` normalizes to that name. The link vocabulary applies to the new kinds and to object links on a phase. Legacy bare ids stay valid. Filing a phase with an empty workflow is ambiguous (`roadmap-planning` and `roadmap-change`), so callers pass `--workflow`.
- DN-60: `independent_of` stays one role. The challenger has `independent_of: roadmapper`. D5 `same_family` uses the session that submitted the step, so a roadmapper drafter and a releaser drafter are both covered. No grammar change. Existing golden bytes for planner, builder, and reviewer stay. The submitting drafter gets `self_verify`. A second session of the drafting role gets `wrong_role`.
- DN-61: a task is accepted when its status is `done` or `approved` and one of its steps is `accepted`. An epic that `targets` a release counts when its status is `approved` or `done`, it has at least one typed `part_of` task, and every such task is accepted. `release_content_done` reads tasks whose links contain `ships_in` this release, and epics whose links contain `targets` this release. It fails when none exist, or when any is not accepted. Cycle detection is iterative.
- DN-62: no new migration. Kinds and links live in `fields_json` and `links_json`, plus the content tables from migration 8. Schema remains 11. Migrations 8, 9, 10, and 11 are unchanged.
- DN-63: an epic is done only by code (`epic_done_by_guard`). Filing a task for an unapproved epic returns `epic_not_approved`. After the gate approves an epic, `fields.brief.tasks` are filed into `coding-task` with `part_of`.
- DN-64: an owner file enters after `draft` in one transaction. There is no save-and-approve shortcut. The approved pointer stays put while a proposal is pending (`proposal_pending`). Restore copies the revision and starts the same flow. It does not re-validate the copied fields.
- DN-65: `applies_to` stays a string. `roadmap-change` is comma-separated. A value with no comma matches one kind exactly.
- DN-66: release gates keep `then.status: approved`. The engine sets `fields.state` to `frozen` on `release-prepare` approval and to `released` on the last gate of `release-run`. A client cannot set those (`pm_field_enum`). HBoard does not push tags.

## What landed

Kinds `epic`, `release`, `milestone`, `risk`, and `idea` are content records. `phase` is the `roadmap_phase` alias. Field checks run when a revision is proposed (`pm_field_missing`, `pm_field_type`, `pm_field_enum`).

Link types `part_of`, `depends_on`, `targets`, `ships_in`, and `informs` are checked on the new kinds and on typed links of a phase. `blocks` is not stored. Unknown type, missing target, and a wrong kind pair are refused. Tasks and spec rows keep their existing `links_json`.

Guards `links_resolve`, `no_dependency_cycle`, `dates_ordered`, `epic_has_acceptance`, and `release_content_done` are in `ALL_GUARDS`, the E-CFG-019 cell in `docs/CONFIG_ERRORS.md`, and the architecture guard paragraph. DN-92 kept invariant I12 (oldest resource waiter). The new checks are I13 (every `ships_in` target exists) and I14 (an approved revision still matches the pointer).

Example workflows: `examples/hboard/workflows/roadmap-change.yaml`, `examples/hboard/workflows/release-prepare.yaml`, and `examples/hboard/workflows/release-run.yaml`. Example roles `roadmapper`, `releaser`, and `challenger` are in `examples/hboard/roles.yaml`. Team `planning` is in `examples/hboard/teams.yaml`. New grant goldens were generated from `hboard grants` for those three roles. Planner, builder, and reviewer goldens were not rewritten.

Owner cookie routes: `POST /v1/records` for a project-management kind files a proposal after draft. `POST /v1/records/{id}/proposals` proposes or restores. `GET /v1/roadmap`, `GET /v1/releases`, and `GET /v1/releases/{id}` follow the `/v1/board` cursor. Work order 19's `POST /v1/documents/{id}/drift` route stays. Entries for the reads are at the end of `app/docs/UI_API_REQUESTS.md`, after the PL-12, PL-13, and PL-15 sections.

`hboard doctor` warns `PM items have no drafter` when epic, release, milestone, risk, or idea appear in `applies_to` and no role writes that kind. The example configuration includes the three roles, so that warning is absent there. `hboard daemon --check` on that configuration still prints a project line and ends with `ok`.

## Tests

`crates/hboard/tests/pl20_pm.rs` covers the twelve cases named in `docs/TEST_MATRIX.md`: kinds, links, guards, the 10,000-node cycle, role independence, release prepare versus release run, the pending pointer, immutable revision bytes, epic decomposition, the adapter outage, the doctor warning, and the roadmap and release reads. `crates/hboard/tests/c2_atomic.rs` lists `file_owner_proposal` and `propose_record_change`. `crates/hboard/tests/invariants.rs` checks I13 and I14.

## Gate

`bash scripts/verify.sh` on this tree, after the rebase onto `faafc7d`:

```text
== build + cargo test --workspace
   tests: 457 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 396 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 853 tests (default 457 + failpoint 396)
```

An earlier run, on `fea5880`, stopped in `root_without_override_follows_the_embedded_bundle_source` because the location was `/app/?project=default` while that revision of the test expected `/login`. The same assertion failed with this diff removed. `GET /` is still the `root` handler, and that function still redirects to `/app/` or `/app/?` plus the query. Work order 19 changed the test so every build, including the placeholder bundle, expects `/app/?project=default` and `cache-control: no-store`. The new roadmap and release routes are not on that path. The test was not weakened. Nothing under `app/` was edited except the append to `app/docs/UI_API_REQUESTS.md`. The gate above includes that test and passed.

## Real daemon

Temp home, `target/debug/hboard daemon`, example config copied to the project `.hboard`. The daemon this process started was stopped when the probe finished. The shared-checkout daemon was not touched. The UI secret is not copied here.

```text
DAEMON listening on 127.0.0.1:53602
==== hboard file epic roadmap-change ====
record: default#rec-100052cc40c00487
run: run-ae2f486fe6fc1df0
step: step-799edf942185a9ce
==== hboard file release release-run ====
record: default#rec-37c3d45c29054576
run: run-7b26d21c55b616fd
step: step-a96b2747b3c3bdde
==== hboard file release release-prepare (expect refuse) ====
release_content_not_done. The release has no ships_in task and no epic that targets it. Next: Finish and accept the linked tasks and epics, then submit again.
prepare_exit:1
==== cookie POST epic ====
HTTP/1.1 200 OK
cache-control: no-store
{"ok":true,"result":{"entered_after":"draft","record_id":"default#rec-d879cf1b3c9ad1c8","run_id":"run-0dd14dfeace72679","step_id":"step-7fed4e0ba3dae1a1","workflow":"roadmap-change"}}
==== cookie POST release-run ====
HTTP/1.1 200 OK
cache-control: no-store
{"ok":true,"result":{"entered_after":"draft","record_id":"default#rec-653ae9c9b72f9634","run_id":"run-62c32df710ae5107","step_id":"step-172d1bb73dca2439","workflow":"release-run"}}
==== cookie POST release-prepare ====
HTTP/1.1 409 Conflict
cache-control: no-store
{"error":{"code":"release_content_not_done","next":"Finish and accept the linked tasks and epics, then submit again.","rule":"The release has no ships_in task and no epic that targets it."},"ok":false}
==== GET /v1/roadmap?project=default ====
HTTP/1.1 200 OK
cache-control: no-store
{"later":[{"epics":[{"blockers":[],"done":false,"goal":"Ship the planner","id":"default#rec-100052cc40c00487","progress":{"done":0,"total":0},"status":"open"},{"blockers":[],"done":false,"goal":"Cookie epic","id":"default#rec-d879cf1b3c9ad1c8","progress":{"done":0,"total":0},"status":"open"}],"goal":"","horizon":"later","id":null,"order":0}],"next":[],"now":[]}
==== GET /v1/releases?project=default ====
HTTP/1.1 200 OK
cache-control: no-store
{"releases":[{"checklist":{"done":0,"total":0},"content":{"epics":[],"tasks":[]},"id":"default#rec-37c3d45c29054576","notes_ref":"","state":"planned","target_date":"2026-12-31","version":"1.0.0"},{"checklist":{"done":0,"total":0},"content":{"epics":[],"tasks":[]},"id":"default#rec-653ae9c9b72f9634","notes_ref":"","state":"planned","target_date":"2027-01-15","version":"1.1.0"}]}
```

A second start of that same temp-home daemon fetched the release detail. The id was percent-encoded.

```text
DAEMON listening on 127.0.0.1:54408
==== GET /v1/releases/default%23rec-37c3d45c29054576?project=default ====
HTTP/1.1 200 OK
cache-control: no-store
{"release":{"checklist":{"done":0,"total":0},"content":{"epics":[],"tasks":[]},"id":"default#rec-37c3d45c29054576","notes_ref":"","state":"planned","target_date":"2026-12-31","version":"1.0.0"}}
==== GET /v1/releases/default#rec-37c3d45c29054576 ====
HTTP/1.1 404 Not Found
cache-control: no-store
{"error":"not found"}
```

An unencoded `#` is a URL fragment, so that request was `/v1/releases/default` and returned `{"error":"not found"}`.

## What remains

DN-67 and DN-68 are unused. This order does not push git tags. It does not add a questions table or any other migration. Migration 11 (`session_loops`) belongs to work order 22 and was not rewritten. The roadmap and release pages in the app are a later order. The API shapes are in `app/docs/UI_API_REQUESTS.md`.
