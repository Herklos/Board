#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/exact-env.sh"
free_kb="$(df -Pk "$app_dir" | awk 'END { print $4 }')"
if (( free_kb < 3 * 1024 * 1024 )); then
    echo 'NOT RUN: less than 3 GB free disk space' >&2
    exit 1
fi

case "${1:-}" in
    world) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/world.ts" "$@" ;;
    lifecycle) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-session-lifecycle.ts" "$@" ;;
    sessions) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-sessions.ts" "$@" ;;
    hiddentab) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-hidden-tab.ts" "$@" ;;
    retention) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-retention.ts" "$@" ;;
    live) shift; timeout -k 15 1350 "$bun_bin" "$app_dir/scripts/check-live.ts" "$@" ;;
    faults) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-faults.ts" "$@" ;;
    decisions) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-decisions.ts" "$@" ;;
    decisions-live) shift; timeout -k 15 90 "$bun_bin" "$app_dir/scripts/check-decisions-live.ts" "$@" ;;
    forms) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-forms.ts" "$@" ;;
    speed) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-speed.ts" "$@" ;;
    arrivals) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-arrivals.ts" "$@" ;;
    nodes) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-node-growth.ts" "$@" ;;
    corpus) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-corpus.ts" "$@" ;;
    aged) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-aged.ts" "$@" ;;
    appearance) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-appearance.ts" "$@" ;;
    layout) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-layout.ts" "$@" ;;
    settings) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-settings.ts" "$@" ;;
    planning) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-planning.ts" "$@" ;;
    loop) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-loop.ts" "$@" ;;
    loop-real) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-loop-real.ts" "$@" ;;
    agents) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-agents.ts" "$@" ;;
    agent-runner) shift; timeout -k 15 120 "$bun_bin" "$app_dir/scripts/check-agent-runner.ts" "$@" ;;
    validator-usage) shift; timeout -k 15 540 "$bun_bin" "$app_dir/scripts/check-validator-usage.ts" "$@" ;;
    domains) shift; timeout -k 15 90 "$bun_bin" "$app_dir/scripts/check-domains.ts" "$@" ;;
    *) echo 'Usage: e2e-ui.sh {world <name>|layout <name> [width] [screen]|settings [world]|agents [world]|agent-runner|validator-usage|domains|loop|loop-real|planning|decisions|decisions-live|faults|live [seconds]|sessions|lifecycle [--expiry]|appearance|aged|corpus|forms|speed|retention|hiddentab|arrivals|nodes}' >&2; exit 2 ;;
esac
