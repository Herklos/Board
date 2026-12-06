#!/usr/bin/env bash
# Remove the user-level unit and the installed binary.
# Never deletes the daemon home. Never kills a daemon this script did not start.
set -euo pipefail
unset HBOARD_URL || true

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging-common.sh
source "$SCRIPT_DIR/packaging-common.sh"

refuse_root "uninstall"

prefix="${HOME:?HOME is required}/.local"
while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix)
            [[ $# -ge 2 ]] || die "uninstall: --prefix needs a directory"
            prefix=$2
            shift 2
            ;;
        *)
            die "uninstall: unknown argument $1"
            ;;
    esac
done
prefix=$(expand_prefix "$prefix")

uid=$(id -u)
case "$(uname -s)" in
    Darwin)
        if launchctl print "gui/${uid}/dev.hboard.daemon" >/dev/null 2>&1; then
            launchctl bootout "gui/${uid}/dev.hboard.daemon"
        fi
        ;;
    Linux)
        if command -v systemctl >/dev/null 2>&1; then
            if systemctl --user is-active --quiet hboard.service; then
                systemctl --user disable --now hboard.service
            fi
        fi
        ;;
    *)
        die "unsupported OS $(uname -s). Builds and installs are host-only."
        ;;
esac

if daemon_for_this_home "$prefix"; then
    echo "A daemon for this home is still running. The binary was left in place."
    echo "Stop it with: $prefix/bin/hboard stop"
    exit 1
fi

dest=$(unit_dest "$HOME")
rm -f "$dest"
rm -f "$prefix/bin/hboard" "$prefix/bin/hboard-runner"
echo "removed $prefix/bin/hboard and $prefix/bin/hboard-runner"
