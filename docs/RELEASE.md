# Release checklist (by hand; no CI)

1. `git pull --ff-only` on main; working tree clean.
2. `bash scripts/verify.sh` prints `VERIFY OK <n> tests` on this exact tree.
3. Clean-clone proof: clone into a temp dir, `cargo test --workspace` three
   times, all green (R1).
4. `hboard doctor` on the example config exits 0 or only warnings you accept.
5. Update CHANGELOG.md: move `0.1.0-dev` under a version heading, add the
   release date, keep the keep-a-changelog sections.
6. Bump `version` in the workspace crates' Cargo.toml (all four at once) and
   commit `release: <version>`.
7. Run verify again on the bumped tree.
8. Tag: `git tag -a v<version> -m "HBoard <version>"` and push the tag.
   Do not publish crates or change repository settings from an agent session;
   publishing is an owner action.
