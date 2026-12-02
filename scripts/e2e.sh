#!/usr/bin/env bash
# Work orders 7-8: run the E2E tests (reality scenarios, volume, abuse, the
# W8-4 50-agents x 100-seeds concurrency redo). Tests that would add more
# than 60 s to scripts/verify.sh live behind #[ignore] in these files and are
# run here with --include-ignored. Fails if the number of entries in the
# temp dir changes (leaked fixtures).
set -euo pipefail
cd "$(dirname "$0")/.."

tmp_root="${TMPDIR:-/tmp}"
# count only this project's fixtures (the shared TMPDIR has unrelated entries)
count_hboard() { ls -1 "$tmp_root" 2>/dev/null | grep -c '^hboard-'; }
before=$(count_hboard)

for t in e2e_solo_day e2e_concurrency e2e_volume e2e_abuse e2e_auth_matrix e2e_pairing e2e_faults e2e_shim_cli e2e_config_fuzz e2e_time_shutdown; do
    echo "== cargo test -p hboard --test $t (including ignored)"
    timeout 1800 cargo test -p hboard --test "$t" -- --include-ignored
done

after=$(count_hboard)
if [ "$before" -ne "$after" ]; then
    echo "E2E FAIL: hboard-* temp entries $before -> $after" >&2
    exit 1
fi
echo "E2E OK (hboard-* temp entries $before -> $after)"
