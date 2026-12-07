#!/usr/bin/env bash
set -euo pipefail

if [[ $# == 0 ]]; then
    root=$(cd "$(dirname "$0")/.." && pwd)
    shopt -s nullglob
    set -- "$root"/.github/workflows/*.yml "$root"/.github/workflows/*.yaml
    if [[ $# == 0 ]]; then
        echo "check-workflows: no workflows found" >&2
        exit 1
    fi
fi

for workflow in "$@"; do
    [[ -f "$workflow" ]] || { echo "check-workflows: missing $workflow" >&2; exit 1; }
    if grep -Eq '^[^#]*pull_request_target' "$workflow"; then
        echo "check-workflows: $workflow: pull_request_target is forbidden" >&2
        exit 1
    fi
    awk '
        function fail(message) {
            print FILENAME ":" FNR ": " message > "/dev/stderr"
            bad = 1
        }
        function check_secrets(value) {
            gsub(/[Ss][Ee][Cc][Rr][Ee][Tt][Ss][[:space:]]*\.[[:space:]]*GITHUB_TOKEN([^A-Za-z0-9_]|$)/, "", value)
            gsub(/[Ss][Ee][Cc][Rr][Ee][Tt][Ss][[:space:]]*\[[[:space:]]*["\047]GITHUB_TOKEN["\047][[:space:]]*\]/, "", value)
            if (tolower(value) ~ /(^|[^a-z0-9_])secrets([^a-z0-9_]|$)/) {
                fail("only secrets.GITHUB_TOKEN is permitted")
            }
        }
        /^[[:space:]]*(#|$)/ { next }
        {
            line = $0
            sub(/[[:space:]]+#.*$/, "", line)
            if (line ~ /(^|[[:space:]{,])["\047]?uses["\047]?[[:space:]]*:/) {
                ref = line
                sub(/^.*uses["\047]?[[:space:]]*:[[:space:]]*/, "", ref)
                sub(/[[:space:]]+$/, "", ref)
                if (ref ~ /^".*"$/ || ref ~ /^\047.*\047$/) ref = substr(ref, 2, length(ref)-2)
                if (split(ref, parts, "@") != 2 ||
                    parts[1] !~ /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.\/-]+$/ ||
                    length(parts[2]) != 40 || parts[2] !~ /^[[:xdigit:]]+$/) {
                    fail("uses must pin an action to a full commit SHA")
                }
            }
            expression = expression " " line
            while (match(expression, /\$\{\{[^}]*\}\}/)) {
                check_secrets(substr(expression, RSTART, RLENGTH))
                expression = substr(expression, RSTART + RLENGTH)
            }
            if (expression !~ /\$\{\{/) expression = ""
            if (line !~ /^ /) {
                jobs = (line ~ /^jobs:[[:space:]]*$/)
                job = ""
            }
            if (jobs && line ~ /^  [^ ]/) {
                job = (line ~ /^  publish:[[:space:]]*$/ ? "publish" : "")
            }
            indent = match(line, /[^ ]/) - 1
            if (permission && indent <= permission_indent) permission = ""
            if (line ~ /(^|[[:space:]{,])["\047]?permissions["\047]?[[:space:]]*:/) {
                permission_indent = indent
                if (line ~ /^permissions:[[:space:]]*$/) {
                    root_blocks++
                    permission = "root"
                } else if (job == "publish" && line ~ /^    permissions:[[:space:]]*$/) {
                    permission = "publish"
                } else {
                    fail("permissions blocks are permitted only at the root and in publish")
                }
            } else if (permission == "root") {
                if (line ~ /^  contents:[[:space:]]*read[[:space:]]*$/) root_reads++
                else fail("root permissions must be contents: read")
            } else if (permission == "publish" &&
                       line !~ /^      (contents|id-token|attestations):[[:space:]]*write[[:space:]]*$/) {
                fail("unexpected publish permission")
            }
        }
        END {
            if (root_blocks != 1 || root_reads != 1) fail("expected one root permissions block with contents: read")
            exit bad
        }
    ' "$workflow"
done
