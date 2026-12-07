#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 || ! "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
    echo 'Usage: release-notes.sh VERSION' >&2
    exit 2
fi
if [[ "$1" == *-dev* ]]; then
    echo "release-notes: development version $1 cannot be released" >&2
    exit 1
fi

root=$(cd "$(dirname "$0")/.." && pwd)
awk -v version="$1" '
    BEGIN { prefix = "## [" version "] - " }
    /^## / {
        if (found) exit
        if (index($0, prefix) == 1) {
            date = substr($0, length(prefix) + 1)
            if (date ~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]$/) found = 1
        }
        next
    }
    found { print }
    END {
        if (!found) {
            print "release-notes: no dated CHANGELOG section for " version > "/dev/stderr"
            exit 1
        }
    }
' "$root/CHANGELOG.md"
