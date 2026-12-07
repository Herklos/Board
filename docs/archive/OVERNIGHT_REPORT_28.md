# Work order 32: doctor accepts the hooks enroll writes

The starting main tip was `2ed1ec4` (WO-31). No migration, tool, route, or dependency was added. The enroll output, the hook commands, and the goldens are unchanged. DN-105 records the choices.

## The warning

`docs/archive/OVERNIGHT_REPORT_27.md` named it: after `hboard enroll --harness claude-code`, `<role>.settings.json` holds the DN-98 loop hooks, but `harness_file_checks` compared it with `claude_project_files(...)`, which has none. Doctor warned `harness .../<role>.settings.json does not match roles.yaml` and exited 1 on a correct setup.

It was reproduced first. `enrolled_claude_code_and_codex_have_no_harness_warning` starts a real daemon, runs the real `hboard enroll builder --harness claude-code` and `hboard enroll reviewer --harness codex`, then the real `hboard doctor`. Before the fix it failed on that line. `wrong_codex_hook_command_still_warns` also failed: doctor did not look at the Codex `hooks.json` at all.

## The fix

- `crates/hboard/src/doctor.rs`: when the settings file holds the enrolled commands, the expected body is `with_loop_hooks(claude_project_files(...), false)`, the merge enroll runs. Without them it stays `claude_project_files(...)`. The text comparison of the whole file is unchanged.
- `crates/hboard/src/grants.rs`: `with_loop_hooks` is now `pub(crate)` so doctor calls it. No hook JSON was copied.
- Codex: `<role>.toml` had no false warning and is unchanged. For an enrolled Codex role whose `$CODEX_HOME/hooks.json` holds the enrolled commands, doctor adds one line per project. The file is shared with the user's own hooks, so it is compared as JSON with matcher groups in any order, against itself with the enroll merge applied.

| Line | When |
|---|---|
| `ok project <p>: harness <path>/hooks.json matches the hooks hboard enroll writes` | the enrolled hooks are there once each, on their events |
| `warn project <p>: harness <path>/hooks.json does not match the hooks hboard enroll writes -- remove the hboard hook handlers from the file and re-run hboard enroll` | a wrong, duplicated, or missing enrolled hook |

## Evidence

All in `crates/hboard/tests/wo32_harness_hooks.rs`. Each test enrolls through a daemon and runs the doctor binary with HOME and `CODEX_HOME` in a throwaway directory. Each strictness test changes one thing and asserts that the only warning is that file's mismatch, exit 1.

| Case | Test |
|---|---|
| Claude Code and Codex enrolled, no warning, exit 0 (1 only for the placeholder app bundle in a dev build) | `enrolled_claude_code_and_codex_have_no_harness_warning` |
| Settings without hooks compare without hooks | `settings_without_hooks_compare_without_hooks` |
| Changed permission grant | `changed_permission_grant_still_warns` |
| Changed project binding | `changed_project_binding_still_warns` |
| Wrong hook command | `wrong_hook_command_still_warns` |
| Duplicated hook | `duplicated_hook_still_warns` |
| Hook on the wrong event | `hook_on_wrong_event_still_warns` |
| Wrong Codex `hooks.json` command | `wrong_codex_hook_command_still_warns` |
| A user hook added to `hooks.json` after enroll | `user_codex_hook_added_after_enroll_is_not_a_warning` |

`doctor_hook_path_resolves_to_the_running_binary` in `h7_doctor.rs` no longer tolerates the settings line. It asserts no warning other than the placeholder bundle, and the matching exit code.

## Gate

`bash scripts/verify.sh` on this tree, rebased on `origin/main` at `2ed1ec4`: `VERIFY OK 1013 tests (default 540 + failpoint 473)`. That covers `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings`, `cargo test --workspace`, the failpoint test pass, the dependency rules, and the daemon probe. The first run failed `docs_paths_exist` in `b1_readme.rs`, because a backticked phrase in DN-105 ended in a file extension. The phrase was reworded.

## Not touched

`crates/hboard/tests/n7_packaging.rs`, `scripts/install.sh`, `scripts/release.sh`, `packaging/`, `app/`. The gitignored `app/dist` was copied from the main checkout for the gate, as in WO-31. `app/` is unchanged between `d601ce9` and `2ed1ec4`.
