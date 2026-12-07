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
        function check_secrets(value, references_only, suffix) {
            while (match(tolower(value), /(^|[^a-z0-9_])secrets([^a-z0-9_]|$)/)) {
                suffix = substr(value, RSTART + RLENGTH - 1)
                if ((!references_only || suffix ~ /^[[:space:]]*[.[]/) &&
                    suffix !~ /^[[:space:]]*\.[[:space:]]*GITHUB_TOKEN([^A-Za-z0-9_]|$)/ &&
                    suffix !~ /^[[:space:]]*\[[[:space:]]*("GITHUB_TOKEN"|\047GITHUB_TOKEN\047)[[:space:]]*\]/) {
                    fail("only secrets.GITHUB_TOKEN is permitted")
                    return 0
                }
                value = suffix
            }
            return 1
        }
        /^[[:space:]]*(#|$)/ { next }
        {
            line = $0
            sub(/[[:space:]]+#.*$/, "", line)
            if (line ~ /(^|[[:space:]{,])["\047]?uses["\047]?[[:space:]]*:/) {
                if ($0 !~ /[[:space:]]+#[[:space:]]+v[0-9][A-Za-z0-9.+-]*[[:space:]]*$/) {
                    fail("uses must include a version tag comment")
                }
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
            # An if condition can use the context without expression delimiters.
            secrets_ok = check_secrets(line, 1)
            expression = expression " " $0
            while (match(expression, /\$\{\{/)) {
                expression = substr(expression, RSTART + RLENGTH)
                # Single-quoted strings may contain braces. Two adjacent quoted
                # segments also cover an escaped single quote inside a string.
                if (!match(expression, /^([^\047}]|\047[^\047]*\047|})*\}\}/)) {
                    expression = "${{" expression
                    break
                }
                value = substr(expression, 1, RLENGTH)
                expression = substr(expression, RLENGTH + 1)
                if (secrets_ok) check_secrets(value)
            }
            if (expression !~ /\$\{\{/) expression = ""
            if (line !~ /^ /) {
                jobs = (line ~ /^jobs:[[:space:]]*$/)
                job = ""
            }
            if (jobs && line ~ /^  [^ ]/) {
                job = (line ~ /^  publish:[[:space:]]*$/ ? "publish" : "")
                if (job == "publish") publish_jobs++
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
                    publish_blocks++
                } else {
                    fail("permissions blocks are permitted only at the root and in publish")
                }
            } else if (permission == "root") {
                if (line ~ /^  contents:[[:space:]]*read[[:space:]]*$/) root_reads++
                else fail("root permissions must be contents: read")
            } else if (permission == "publish") {
                if (line ~ /^      contents:[[:space:]]*write[[:space:]]*$/) publish_contents++
                else if (line ~ /^      id-token:[[:space:]]*write[[:space:]]*$/) publish_tokens++
                else if (line ~ /^      attestations:[[:space:]]*write[[:space:]]*$/) publish_attestations++
                else fail("unexpected publish permission")
            }
        }
        END {
            if (root_blocks != 1 || root_reads != 1) fail("expected one root permissions block with contents: read")
            if (publish_jobs && (publish_blocks != 1 || publish_contents != 1 ||
                                 publish_tokens != 1 || publish_attestations != 1)) {
                fail("publish must grant write to contents, id-token, and attestations")
            }
            exit bad
        }
    ' "$workflow"
done
