#!/usr/bin/env bash
set -euo pipefail

checker=$(cd "$(dirname "$0")" && pwd)/check-workflows.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
workflow=$tmp/workflow.yml

write_workflow() {
    printf '%s\n' 'permissions:' '  contents: read' 'jobs:' '  test:' "$1" > "$workflow"
}

check_rejected() {
    local name=$1 output
    write_workflow "$2"
    if output=$(bash "$checker" "$workflow" 2>&1); then
        printf 'Unexpectedly accepted: %s\n' "$name" >&2
        exit 1
    fi
    if ! grep -Fq 'only secrets.GITHUB_TOKEN is permitted' <<< "$output"; then
        printf 'Unexpected diagnostic for %s: %s\n' "$name" "$output" >&2
        exit 1
    fi
    printf 'Rejected: %s\n' "$name"
}

check_rejected 'format with closing braces' "    if: \${{ format('}}{0}', secrets.OTHER) }}"
check_rejected 'folded expression' $'    if: >-\n      ${{ secrets\n      .OTHER }}'
check_rejected 'bracket access' "    if: secrets['OTHER']"
check_rejected 'bracket access to the default token' "    if: secrets['GITHUB_TOKEN']"
check_rejected 'spaced member access' '    if: secrets .OTHER'
check_rejected 'mixed case' '    if: SeCrEtS.GITHUB_TOKEN'
check_rejected 'nested functions with braces' "    if: \${{ fromJSON(format('{{\"x\":\"{0}\"}}', secrets.OTHER)).x }}"
check_rejected 'bare context' '    if: secrets'
check_rejected 'serialization' "    if: contains(toJSON(secrets), 'OTHER')"
check_rejected 'nested serialization' "    if: join(fromJSON(toJSON(secrets)), '') != ''"
check_rejected 'bare context before a comma' "    if: contains(secrets, 'OTHER')"
check_rejected 'literal occurrence' '    run: echo secrets.OTHER'
check_rejected 'longer token name' '    if: secrets.GITHUB_TOKEN_OTHER'
check_rejected 'invalid reference after an allowed reference' '    if: secrets.GITHUB_TOKEN && secrets.OTHER # }}'

write_workflow '    if: ${{ secrets.GITHUB_TOKEN && secrets.GITHUB_TOKEN }} # }}'
bash "$checker" "$workflow"
printf 'Accepted: secrets.GITHUB_TOKEN\n'
