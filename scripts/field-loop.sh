#!/usr/bin/env bash
# WO-29 / PL-77: walk the owner through the unverified questions of
# docs/plans/11-session-adapters.md and record what was observed.
# Runs on the owner's machine only, never in CI. It starts no harness, reads
# no credential, and writes only the file named by --out (default: a new file
# under docs/, not committed). --dry-run prints the checklist and writes nothing.
# Usage: bash scripts/field-loop.sh [--dry-run] [--out FILE]
set -euo pipefail
START_DIR="$PWD"
cd "$(dirname "$0")/.."

DRY=0
OUT=""
while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY=1 ;;
        --out)
            shift
            if [ $# -eq 0 ]; then echo "--out needs a file name" >&2; exit 2; fi
            OUT="$1"
            ;;
        -h|--help) sed -n '2,8p' "$0"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

if [ -z "$OUT" ]; then
    OUT="docs/field-loop-$(date -u +%Y%m%dT%H%M%SZ).md"
fi
case "$OUT" in
    /*) ;;
    *) OUT="$START_DIR/$OUT" ;;
esac

# The questions are the "Things I could not verify" items of plan 11 that
# concern unattended recipes. Index 0 and index 4 get a read-only hboard view.
QUESTIONS=(
'Does the Stop hook and the per-role settings apply in a background session (claude --bg)?'
'Does the HBoard token variable reach a session started by a Desktop scheduled task? Do not paste any token into the evidence.'
'What wakes a reviewer that was idle-stopped after an hour, other than a person or claude respawn?'
'Does usage-limit auto-continue apply to claude --bg sessions?'
'Does hboard hook stop find its session (DN-81) under each of: background session, Desktop scheduled task, /loop, /goal?'
)

show_hint() {
    local cmd=""
    case "$1" in
        0) cmd="doctor" ;;
        4) cmd="status" ;;
        *) return 0 ;;
    esac
    if command -v hboard >/dev/null 2>&1; then
        echo "  read-only view: hboard $cmd"
        { hboard "$cmd" 2>&1 | head -n 40; } || true
    else
        echo "  hboard is not on PATH; run hboard $cmd yourself for the daemon's view"
    fi
}

if [ "$DRY" -eq 1 ]; then
    echo "DRY RUN: no hboard command runs, nothing is read from input, nothing is written."
    echo "Would write a new file: $OUT"
    for i in "${!QUESTIONS[@]}"; do
        echo
        echo "Q$((i + 1)). ${QUESTIONS[$i]}"
        echo "  answer: yes, no, partial or skip; then one line of evidence"
    done
    exit 0
fi

# noclobber makes the create fail if the file already exists, so a run never
# overwrites an earlier record.
set -o noclobber
if ! { printf '# Field loop run %s\n\nFilled in by scripts/field-loop.sh. These are the owner observations, not agent results. Not committed automatically.\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$OUT"; } 2>/dev/null; then
    echo "refusing to write: $OUT already exists or its directory is missing" >&2
    exit 1
fi
set +o noclobber

for i in "${!QUESTIONS[@]}"; do
    n=$((i + 1))
    echo
    echo "Q$n. ${QUESTIONS[$i]}"
    show_hint "$i"
    answer=""
    while :; do
        printf 'Observed (yes / no / partial / skip): '
        if ! IFS= read -r answer; then
            echo >&2
            echo "input ended; recorded so far in $OUT" >&2
            exit 1
        fi
        case "$answer" in
            yes|no|partial|skip) break ;;
            *) echo "  type yes, no, partial or skip" ;;
        esac
    done
    evidence="not observed"
    if [ "$answer" != "skip" ]; then
        printf 'Evidence, one line: '
        IFS= read -r evidence || evidence=""
    fi
    {
        printf '\n### Q%s. %s\n\n' "$n" "${QUESTIONS[$i]}"
        printf -- '- observed: %s\n' "$answer"
        printf -- '- evidence: %s\n' "$evidence"
    } >> "$OUT"
done

echo
echo "Recorded in $OUT"
