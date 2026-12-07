# Agent notes

## Rust quality gate

A Rust change is done when these passed and the output is the evidence:

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings`
- `cargo test --workspace`

`bash scripts/verify.sh` is the full gate. It also builds the failpoints feature, checks the dependency rules, and probes a daemon. Do not weaken that script, `[workspace.lints]`, `rustfmt.toml`, or `rust-toolchain.toml` to make a change pass.

Lint levels live in the workspace `Cargo.toml`. Every member opts in with `[lints] workspace = true`. The toolchain is pinned in `rust-toolchain.toml` so a new rustc does not add lints under an unattended run.

An outer `#[allow]` is a hard error. The exception form is `#[expect(lint, reason = "why this item is an exception")]` on the narrowest item. `#[expect]` warns when the lint stops firing, so the exception expires. A crate-level `#![allow]` is only for integration tests under `tests/`, and it still needs a `reason`.

When running the gate in stages, keep `n7_packaging` and `b1_readme` last.
For changes touching `app/`, run `bash app/scripts/ui-verify.sh` immediately
before `b1_readme`.

## Panic policy

`unwrap` and `expect` are denied in library and application code. Inline `#[cfg(test)]` modules may `unwrap` (`allow-unwrap-in-tests` in `clippy.toml`). `expect` stays denied there. Integration tests under `tests/` may panic. That exception is the attribute already at the top of those files. Do not copy it into `src/`.

Panic only for a broken invariant, and say which one. Fallible work returns `Result` and propagates with `?`.

## Borrowing and async

End a borrow before cloning. A clone added only to satisfy the borrow checker can drop later writes on the copy. Do not hold a `std::sync` or `parking_lot` guard across `.await`. `std::sync::Mutex` is for data. `tokio::sync::Mutex` is only for a guard that must span an await.

## Dependencies

Before calling a crate API this repository does not already use, read the version locked in `Cargo.lock`. `hboard-core` must not depend on tokio, axum, reqwest, or rusqlite. Only `hboard-sqlite` depends on rusqlite.
