# Overnight report 30: recipes for unattended roles and the field-test script (WO-29, PL-77)

Starting point: `origin/main` at `9a37cf9` (WO-27). Written by a build agent, finished and gated by the reviewer.

## What changed

- `ROLE_RECIPES_TEXT` in `crates/hboard-core/src/engine/work_loop.rs` holds four recipes for keeping a role running without a person: `claude --bg`, a Desktop scheduled task, `/loop` and `/goal`. Each names its source page and read date, what it needs, what it does not do and its documented limits. The six skill copies (`.hboard/skills` and `examples/hboard/skills`) carry it after the standing text. The session-start hook still prints only `STANDING_TEXT` (DN-107).
- `scripts/field-loop.sh` and `scripts/field-loop.fish` walk the owner through the five unverified questions of `docs/plans/11-session-adapters.md` and write the answers to one new file. `--dry-run` writes nothing. They start no harness, read no credential and never overwrite an earlier file.
- `docs/FIELD_TEST.md` gains the questions U1 to U5 with empty cells. They stay empty until the owner runs the test.

## Checked against the sources on 2026-12-03

The reviewer re-read the Desktop scheduled tasks page and the `/goal` page. The recipes match them: a catch-up run for the most recently missed time within seven days, a run skipped while the previous one is going, the forms' once-an-hour limit, `/goal` unavailable when hooks are disabled or only managed hooks are allowed, an evaluator that runs no command, evaluation billed on top, one goal per session. The `--bg` and `/loop` limits come from plan 11, read the same day.

## Not done

- No recipe was run. Whether the Stop hook and role settings apply in a background session, whether the token variable reaches a Desktop session and the other questions are still open (U1 to U5).
- Terms and billing for unattended runs on a subscription are the owner's decision (open question 41).
