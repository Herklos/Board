#!/usr/bin/env bash
# Host-only release archive. Does not tag, push, or publish.
# Test hooks: --check-status (JSON on stdin), --prove-binary PATH, --print-name.
set -euo pipefail
unset HBOARD_URL || true

ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=packaging-common.sh
source "$ROOT/scripts/packaging-common.sh"

prove_embedded() {
    local bin="$1"
    [[ -n "$bin" && -x "$bin" ]] || die "release: --prove-binary needs an executable"
    if [[ "$bin" != /* ]]; then
        bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
    fi
    local work
    work=$(mktemp -d "${TMPDIR:-/tmp}/hboard-prove-XXXXXX")
    # Subshell so the EXIT trap fires when this proof ends, including on failure.
    # macOS bash 3.2 has no RETURN trap. Do not use `local` in the subshell.
    (
        pid=""
        cleanup() {
            status=$?
            if [[ -n "${pid:-}" ]]; then
                kill "$pid" 2>/dev/null || true
                wait "$pid" 2>/dev/null || true
            fi
            rm -rf "$work"
            exit "$status"
        }
        trap cleanup EXIT
        export HOME="$work/home"
        unset HBOARD_URL || true
        mkdir -p "$HOME/.hboard/default" "$work/project"
        cat > "$HOME/.hboard/daemon.yaml" <<EOF
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $work/project
    trunk: main
    adapter: sqlite
    db_path: $HOME/.hboard/default/board.db
EOF
        cd "$work/project"
        "$bin" up --foreground >"$work/up.out" 2>"$work/up.err" &
        pid=$!
        addr=""
        for _i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
            if [[ -f "$HOME/.hboard/daemon.addr" ]]; then
                addr=$(tr -d '[:space:]' < "$HOME/.hboard/daemon.addr")
                if [[ -n "$addr" ]]; then
                    break
                fi
            fi
            if ! kill -0 "$pid" 2>/dev/null; then
                echo "release: daemon exited before listening" >&2
                cat "$work/up.err" >&2 || true
                exit 1
            fi
            sleep 1
        done
        if [[ -z "$addr" ]]; then
            echo "release: daemon.addr was not written" >&2
            cat "$work/up.err" >&2 || true
            exit 1
        fi
        json=$("$bin" status --json --url "$addr") || {
            echo "release: status failed" >&2
            cat "$work/up.err" >&2 || true
            exit 1
        }
        source_name=$(printf '%s\n' "$json" | app_source_from_json) || die "release: status JSON has no app.source"
        require_dist_source "$source_name"
    )
}

stage_release() {
    local root="$1" bin="$2" dest_parent="$3"
    local version base stage archive
    version=$(package_version "$root/crates/hboard/Cargo.toml")
    base=$(artifact_base "$version")
    stage="$dest_parent/$base"
    rm -rf "$stage"
    mkdir -p "$stage/packaging"
    cp "$bin" "$stage/hboard"
    chmod 755 "$stage/hboard"
    cp "$root/README.md" "$stage/README.md"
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
(cd "$ROOT" && cargo build --release --locked)
prove_embedded "$ROOT/target/release/hboard"
bash "$ROOT/scripts/verify.sh"
mkdir -p "$ROOT/dist-release"
stage_release "$ROOT" "$ROOT/target/release/hboard" "$ROOT/dist-release"
