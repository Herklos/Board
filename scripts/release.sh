#!/usr/bin/env bash
# Host-only release archive. Does not tag, push, or publish.
# Test hooks: --check-status (JSON on stdin), --prove-binary PATH, --print-name, --stage BIN_DIR OUTPUT_DIR.
set -euo pipefail
unset HBOARD_URL || true

ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=packaging-common.sh
source "$ROOT/scripts/packaging-common.sh"

stage_release() {
    local root="$1" bin="$2" dest_parent="$3"
    local version base stage archive
    version=$(package_version "$root/crates/hboard/Cargo.toml")
    base=$(artifact_base "$version")
    stage="$dest_parent/$base"
    verify_binary_pair "$bin/hboard" "$bin/hboard-runner" "$version"
    rm -rf "$stage"
    mkdir -p "$stage/packaging" "$stage/bin"
    install -m 755 "$bin/hboard" "$bin/hboard-runner" "$stage/bin/"
    cp "$root/README.md" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$stage/"
    cp "$root/docs/RELEASE.md" "$stage/RELEASE.md"
    cp "$root/packaging/hboard.service" "$stage/packaging/hboard.service"
    cp "$root/packaging/dev.hboard.daemon.plist" "$stage/packaging/dev.hboard.daemon.plist"
    cp "$root/scripts/install.sh" "$stage/install.sh"
    cp "$root/scripts/install.fish" "$stage/install.fish"
    cp "$root/scripts/uninstall.sh" "$stage/uninstall.sh"
    cp "$root/scripts/uninstall.fish" "$stage/uninstall.fish"
    cp "$root/scripts/packaging-common.sh" "$stage/packaging-common.sh"
    chmod 755 "$stage/install.sh" "$stage/install.fish" "$stage/uninstall.sh" "$stage/uninstall.fish"
    write_tree_sums "$stage"
    archive="$dest_parent/$base.tar.gz"
    rm -f "$archive"
    COPYFILE_DISABLE=1 tar -czf "$archive" -C "$dest_parent" "$base"
    write_one_sum "$archive" "$dest_parent/SHA256SUMS"
    echo "release: $archive"
}

mode="${1:-}"
case "$mode" in
    --check-status)
        source_name=$(app_source_from_json) || die "release: status JSON has no app.source"
        require_dist_source "$source_name"
        exit 0
        ;;
    --prove-binary)
        [[ $# -eq 2 ]] || die "release: --prove-binary needs a path"
        prove_embedded "$2"
        exit 0
        ;;
    --stage)
        [[ $# -eq 3 ]] || die "release: --stage needs a binary directory and output directory"
        stage_release "$ROOT" "$2" "$3"
        exit 0
        ;;
    --print-name)
        version=$(package_version "$ROOT/crates/hboard/Cargo.toml")
        artifact_base "$version"
        exit 0
        ;;
    "")
        ;;
    *)
        die "release: unknown argument $mode"
        ;;
esac

refuse_root "release"
if ! git -C "$ROOT" diff --quiet || ! git -C "$ROOT" diff --cached --quiet; then
    die "release: tracked tree is not clean"
fi
bash "$ROOT/app/scripts/setup.sh"
bash "$ROOT/app/scripts/build.sh"
if [[ ! -f "$ROOT/app/dist/index.html" ]]; then
    die "release: app/dist/index.html is missing. Build the UI with bash app/scripts/setup.sh and bash app/scripts/build.sh."
fi
(cd "$ROOT" && cargo build --release --locked -p hboard --bins)
prove_embedded "$ROOT/target/release/hboard"
bash "$ROOT/scripts/verify.sh"
mkdir -p "$ROOT/dist-release"
stage_release "$ROOT" "$ROOT/target/release" "$ROOT/dist-release"
