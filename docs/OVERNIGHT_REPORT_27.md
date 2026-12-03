# Work order 31: stuck-session read errors and the hook PATH in doctor

The starting main tip was `a7f8a3d` (WO-24). No migration, tool, route, or dependency was added. The hook commands, the enroll output, and the goldens are unchanged. DN-104 records the choices.

## 1. A failed stuck-session read is visible

`needs_you` in `crates/hboard/src/api/server.rs` read `stuck_session_items(&engine).unwrap_or_default()`, so a store error looked like an empty list.

The other sections of the same handler (approvals, needs check, waiting spec rows, the step and record expansions, questions, holds, drift) all degrade on a store error and the response stays HTTP 200. The order asks to follow them, so `stuck_sessions` degrades as well, with an explicit marker: it is JSON `null` when the read fails. The other six keys keep their values and order. When the read succeeds, the bytes are unchanged, `[]` when nothing is stuck.

The failpoint `stuck_sessions_read` returns a backend `StoreError` before the store call. It exists only under `--features failpoints`, so the `h1_nofailpoints` binary scan still passes.

What a client sees is in `docs/LOOP_UI_CONTRACT.md`: `null` means "could not be read", show that and keep the rest of the inbox, never read it as `[]`.

| Check | Evidence |
|---|---|
| Store error gives `"stuck_sessions":null`, HTTP 200, holds still present | `stuck_session_read_error_is_null_not_an_empty_list`, which runs the test binary again as a child with `HBOARD_FAILPOINT=stuck_sessions_read`. The child assertion was also run once without the failpoint and failed on `"stuck_sessions":[]`, so the test detects the old behaviour |
| No failure keeps the `[]` bytes | `stuck_session_read_without_failure_keeps_empty_list_bytes` |
| Hand-written writer writes `null` for a failed read and still matches serde for the success case | `hand_written_inbox_matches_serde` |

### `GET /v1/needs-you/all`

Absent from `origin/main` at `a7f8a3d` when this order started and when it was pushed (`git grep needs-you/all origin/main` is empty). Note for WO-26 (round 4): apply the same rule there. A failed stuck-session read for one project must not become an empty list. Write `null` for that project's section or otherwise mark it, and document it in `docs/LOOP_UI_CONTRACT.md`.

### Note for the UI

`origin/ui/loop-state` (`app/ui/inbox.ts`, `presentStuckSessions`) returns `[]` for anything that is not an array, so `null` currently renders as "nothing stuck". It does not crash, but it hides the error again. A UI order should show a "stuck sessions could not be loaded" line when the value is `null`.

## 2. Doctor checks the hook PATH

For each role of each selected project, doctor looks for the exact commands enroll writes (DN-98): `<role>.settings.json` in the project's harness directory for Claude Code, and `$CODEX_HOME/hooks.json` (default `~/.codex`) for a role that has a Codex `<role>.toml`. A file with other handlers only does not count. When the commands are there, doctor takes the first executable `hboard` in its own PATH order and compares its canonical path with the canonical path of the running binary.

| Outcome | Line |
|---|---|
| Same binary | `ok project <p>: role <r> hook PATH resolves to the running hboard` |
| Not found | `warn project <p>: role <r> hook PATH does not find hboard -- put the running hboard first on the harness PATH (fish: fish_add_path --move -- '<dir>'; bash: export PATH='<dir>':"$PATH")` |
| Different binary | `warn ... hook PATH finds a different hboard at <path> -- ...` with the same fix line |
| No enrolled hooks | no line |

`<dir>` is the running binary's directory, quoted for each shell. Exit codes keep their meaning: an ok line changes nothing and a warning gives 1, never 2. The check reads metadata only. It writes no file, starts no process, and uses no network.

The harness checks now load roles with the configured roles library, as the `.hboard validates` check already did. Before, a project whose roles use `use:` failed `BoardConfig::load` and skipped all harness checks.

| Check | Test |
|---|---|
| Same binary, exit code unchanged | `doctor_hook_path_resolves_to_the_running_binary` |
| Not found, exact fix line, exit 1 | `doctor_hook_path_warns_when_hboard_is_not_found` |
| Different binary earlier in PATH, exit 1 | `doctor_hook_path_warns_when_hboard_resolves_elsewhere` |
| No enrolled hooks, no line | `doctor_hook_path_is_silent_without_enrolled_hooks` |
| Detection matches each scope's commands and ignores custom handlers | `has_loop_hooks_matches_the_written_scope_only` |

The tests run the real binary with a PATH they control and HOME in a throwaway directory. The hook files come from `hboard::grants::write_harness_files`, the function enroll uses.

## Gate

`bash scripts/verify.sh` on this tree, rebased on `origin/main` at `a7f8a3d`: `VERIFY OK 995 tests (default 531 + failpoint 464)`. That covers `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings`, `cargo test --workspace`, the failpoint test pass, the dependency rules, and the daemon probe.

The worktree had no `app/dist`, so the first run embedded the placeholder bundle and `launchd_restarts_the_daemon_it_started` in `n7_packaging.rs` failed on doctor's "embedded app bundle: placeholder" warning. That test needs a dist-embedded binary. `app/` is unchanged between `d601ce9` and `a7f8a3d`, so the gitignored `app/dist` built in the main checkout was copied in for the run. No tracked file under `app/` changed.

## Pre-existing doctor warning found (WO-25)

After `hboard enroll` adds its hooks to `<role>.settings.json`, the file never equals the body doctor compares it with (`claude_project_files`, without hooks). Doctor then warns `harness .../<role>.settings.json does not match roles.yaml` for every enrolled Claude Code role, and the exit code becomes 1. It was not fixed here, because this order forbids changing the enroll output and the fix belongs in that comparison. A follow-up should compare against the settings with `with_loop_hooks` applied, or ignore the enroll-owned hook handlers. `doctor_hook_path_resolves_to_the_running_binary` tolerates that one line and asserts that no other line warns or fails.

## Not touched

`crates/hboard/tests/n7_packaging.rs`, `scripts/install.sh`, `scripts/release.sh`, `packaging/`, `app/`.
