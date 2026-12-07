#!/usr/bin/env bash
# Install from an unpacked release directory or a .tar.gz archive.
# User-level only. No network. Checksums are verified before any install write.
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging-common.sh
source "$SCRIPT_DIR/packaging-common.sh"

if [[ -d "$SCRIPT_DIR/packaging" ]]; then
    PKG_ROOT=$SCRIPT_DIR
elif [[ -d "$SCRIPT_DIR/../packaging" ]]; then
    PKG_ROOT=$(cd "$SCRIPT_DIR/.." && pwd)
else
    die "install: missing packaging units"
fi

refuse_root "install"

prefix="${HOME:?HOME is required}/.local"
project=""
force=0
do_enable=1
service_only=0
release=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix)
            [[ $# -ge 2 ]] || die "install: --prefix needs a directory"
            prefix=$2
            shift 2
            ;;
        --project-dir)
            [[ $# -ge 2 ]] || die "install: --project-dir needs a directory"
            project=$2
            shift 2
            ;;
        --force)
            force=1
            shift
            ;;
        --service-only)
            service_only=1
            shift
            ;;
        --no-enable)
            do_enable=0
            shift
            ;;
        --)
            shift
            break
            ;;
        -*)
            die "install: unknown option $1"
            ;;
        *)
            if [[ -n "$release" ]]; then
                die "install: unexpected argument $1"
            fi
            release=$1
            shift
            ;;
    esac
done

if [[ "$service_only" -eq 1 && "$do_enable" -eq 1 ]]; then
    die "install: --service-only requires --no-enable"
fi

[[ -n "$project" ]] || die "install: --project-dir is required"
[[ -n "$release" ]] || die "install: pass an unpacked release directory or a .tar.gz archive"

extract_tmp=""
stage=""
cleanup() {
    status=$?
    if [[ -n "$extract_tmp" && -d "$extract_tmp" ]]; then
        rm -rf "$extract_tmp"
    fi
    if [[ -n "$stage" && -d "$stage" ]]; then rm -rf "$stage"; fi
    exit "$status"
}
trap cleanup EXIT

require_sums() {
    local sums="$1" label="$2"
    [[ -s "$sums" ]] || die "install: missing SHA256SUMS ($label)"
    sha256_check_file "$sums" || die "install: checksum mismatch"
}

if [[ -d "$release" ]]; then
    release=$(abs_existing_dir "$release")
    require_sums "$release/SHA256SUMS" "$release"
elif [[ -f "$release" ]]; then
    case "$release" in
        *.tar.gz|*.tgz) ;;
        *) die "install: $release is not a directory or a .tar.gz archive" ;;
    esac
    outer="$(cd "$(dirname "$release")" && pwd)/SHA256SUMS"
    require_sums "$outer" "beside the archive"
    extract_tmp=$(mktemp -d "${TMPDIR:-/tmp}/hboard-unpack-XXXXXX")
    COPYFILE_DISABLE=1 tar -xzf "$release" -C "$extract_tmp"
    unpacked=""
    while IFS= read -r packed; do
        if [[ -n "$packed" ]]; then
            unpacked=$(cd "$(dirname "$(dirname "$packed")")" && pwd)
            break
        fi
    done < <(find "$extract_tmp" -type f -path "*/bin/hboard")
    [[ -n "$unpacked" ]] || die "install: archive has no hboard binary"
    require_sums "$unpacked/SHA256SUMS" "inside the archive"
    release=$unpacked
else
    die "install: release not found: $release"
fi

for executable in "$release/bin/hboard" "$release/bin/hboard-runner"; do
    [[ -f "$executable" && -x "$executable" ]] || die "install: missing executable $executable"
    # The verified tree manifest must actually list both executables.
    awk -v file="bin/${executable##*/}" '$2 == file || $2 == "./" file { found=1 } END { exit !found }' \
        "$release/SHA256SUMS" || die "install: checksum missing for $executable"
done
verify_binary_pair "$release/bin/hboard" "$release/bin/hboard-runner"

project=$(abs_existing_dir "$project")
if is_daemon_home_dir "$project"; then
    die "install: refusing --project-dir $project (it is the daemon home)"
fi

prefix=$(expand_prefix "$prefix")
reject_odd_path prefix "$prefix"
reject_odd_path project "$project"
reject_odd_path home "${HOME:?}"

# Writes start here. Checksums and the daemon-home check have already passed.
if [[ "$service_only" -eq 0 ]]; then
    mkdir -p "$prefix/bin"
    for destination in "$prefix/bin/hboard" "$prefix/bin/hboard-runner"; do
        [[ ! -d "$destination" ]] || die "install: destination is a directory: $destination"
    done
    stage=$(mktemp -d "$prefix/bin/.hboard-install-XXXXXX")
    install -m 755 "$release/bin/hboard" "$release/bin/hboard-runner" "$stage/"
    mv -f "$stage/hboard-runner" "$prefix/bin/hboard-runner"
    mv -f "$stage/hboard" "$prefix/bin/hboard"
    rmdir "$stage"
fi

dest=$(unit_dest "$HOME")
mkdir -p "$(dirname "$dest")"
if [[ -f "$dest" && "$force" -eq 0 ]]; then
    echo "unit already installed, left unchanged: $dest"
else
    if [[ -f "$dest" && "$force" -eq 1 ]]; then
        if [[ -e "$dest.bak" ]]; then
            cp "$dest" "$dest.bak.$(date +%Y%m%d%H%M%S)"
        else
            cp "$dest" "$dest.bak"
        fi
    fi
    render_unit "$(unit_template "$PKG_ROOT")" "$dest" "$prefix" "$project" "$HOME"
    chmod 644 "$dest"
fi

if [[ "$service_only" -eq 1 ]]; then
    exit 0
fi

unset HBOARD_URL || true
mkdir -p "$HOME/.hboard"

listen_busy() {
    local yaml="$HOME/.hboard/daemon.yaml"
    local listen host port
    if [[ -f "$yaml" ]]; then
        listen=$(listen_from_yaml "$yaml" || true)
        listen=${listen//\"/}
        listen=${listen//\'/}
        listen=${listen// /}
        [[ -n "$listen" ]] || return 1
        case "$listen" in
            *:*)
                host=${listen%:*}
                port=${listen##*:}
                ;;
            *)
                return 1
                ;;
        esac
        if tcp_open "$host" "$port"; then
            return 0
        fi
        return 1
    fi
    if tcp_open 127.0.0.1 7878; then
        return 0
    fi
    return 1
}

enable_service() {
    local unit="$1"
    local uid
    uid=$(id -u)
    case "$(uname -s)" in
        Darwin)
            if launchctl print "gui/${uid}/dev.hboard.daemon" >/dev/null 2>&1; then
                echo "service dev.hboard.daemon is already loaded; left it in place"
                return 0
            fi
            launchctl bootstrap "gui/${uid}" "$unit"
            ;;
        Linux)
            command -v systemctl >/dev/null 2>&1 || die "install: systemctl is not available"
            systemctl --user daemon-reload
            systemctl --user enable --now hboard.service
            ;;
        *)
            die "unsupported OS $(uname -s). Builds and installs are host-only."
            ;;
    esac
}

set +e
(
    cd "$project" || exit 2
    "$prefix/bin/hboard" doctor
)
doctor_rc=$?
set -e
echo "hboard doctor exited ${doctor_rc}"

running=0
if daemon_for_this_home "$prefix"; then
    running=1
fi
busy=0
if listen_busy; then
    busy=1
fi

if [[ "$do_enable" -eq 1 && "$running" -eq 0 && "$busy" -eq 0 ]]; then
    enable_service "$dest"
elif [[ "$do_enable" -eq 1 ]]; then
    echo "A daemon for this home was left running."
    echo "Restart it with: $prefix/bin/hboard restart"
    echo "Stop it with: $prefix/bin/hboard stop"
fi

machine=$(hostname 2>/dev/null || true)
[[ -n "$machine" ]] || machine="this-machine"
kind=$(shell_kind)
cat <<EOF
Next:
  $prefix/bin/hboard doctor
  $prefix/bin/hboard up --foreground
  $prefix/bin/hboard enroll --all --machine $machine --shell $kind
  $prefix/bin/hboard status
  $prefix/bin/hboard restart
  $prefix/bin/hboard stop
EOF
