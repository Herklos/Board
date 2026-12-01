#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
pin="$(cat "$app_dir/exact.pin")"
if [[ ! "$pin" =~ ^[0-9a-f]{40}$ ]]; then
    echo 'app/exact.pin must contain one commit SHA.' >&2
    exit 1
fi

if [[ ! -d "$exact_dir/.git" ]]; then
    git init "$exact_dir"
    git -C "$exact_dir" remote add origin https://github.com/expo/exact.git
    git -C "$exact_dir" fetch --depth 1 origin "$pin"
    git -C "$exact_dir" checkout --detach "$pin"
fi
cd "$exact_dir"
if [[ "$(git rev-parse HEAD)" != "$pin" ]]; then
    echo 'The Exact checkout differs from app/exact.pin.' >&2
    exit 1
fi
git diff --exit-code HEAD -- bun.lock Cargo.lock
"$bun_bin" install --frozen-lockfile
git diff --exit-code HEAD -- bun.lock Cargo.lock
"$bun_bin" pm untrusted

# Provision the JavaScript web compiler and the web toolchain pinned by Exact.
stable="$(sed -n 's/^channel = "\([^"]*\)"/\1/p' rust-toolchain.toml)"
nightly="$(sed -n "s/^export const WEB_TOOLCHAIN = '\([^']*\)'.*/\1/p" scripts/cargo-check.mjs)"
if [[ -z "$stable" || -z "$nightly" ]]; then
    echo 'Could not extract the two Exact Rust pins.' >&2
    exit 1
fi
mkdir -p "$CARGO_HOME"
rustup toolchain install --no-self-update "$stable" --profile minimal --component rustfmt --component clippy --target wasm32-unknown-unknown
rustup toolchain install --no-self-update "$nightly" --profile minimal --component rust-src --component llvm-tools --component clippy --target wasm32-unknown-unknown
cargo "+$stable" fetch --locked --manifest-path Cargo.toml
sysroot="$(rustc "+$nightly" --print sysroot)"
cargo "+$nightly" fetch --locked --manifest-path "$sysroot/lib/rustlib/src/rust/library/Cargo.toml"
git diff --exit-code HEAD -- bun.lock Cargo.lock
