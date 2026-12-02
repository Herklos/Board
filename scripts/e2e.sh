#!/usr/bin/env bash
# Work orders 7-8: run the E2E tests (reality scenarios, volume, abuse, the
# W8-4 50-agents x 100-seeds concurrency redo). Tests that would add more
# than 60 s to scripts/verify.sh live behind #[ignore] in these files and are
# run here with --include-ignored. Fails if this run leaves temp fixtures.
set -euo pipefail
cd "$(dirname "$0")/.."

# Rust's std::env::temp_dir() uses TMPDIR on Unix. A private root keeps the
# count independent of other test runs and existing files on the machine.
tmp_root=$(mktemp -d "${TMPDIR:-/tmp}/hboard-e2e-run.XXXXXXXX")
trap 'rm -rf -- "$tmp_root"' EXIT
export TMPDIR="$tmp_root"
marker="$tmp_root/.start"
touch "$marker"
new_entries() { find "$tmp_root" -mindepth 1 -maxdepth 1 -newer "$marker" -exec basename {} \;; }
count_entries() { new_entries | awk 'END { print NR+0 }'; }
before=$(count_entries)
previous=$before
failed=0

for t in e2e_solo_day e2e_concurrency e2e_volume e2e_abuse e2e_auth_matrix e2e_pairing e2e_faults e2e_shim_cli e2e_config_fuzz e2e_time_shutdown; do
    echo "== cargo test -p hboard --test $t (including ignored)"
    timeout 1800 cargo test -p hboard --test "$t" -- --include-ignored || failed=1
    current=$(count_entries)
    printf 'E2E temp entries %s: %+d\n' "$t" "$((current - previous))"
    previous=$current
    if [ "$failed" -ne 0 ]; then
        break
    fi
done

after=$(count_entries)
if [ "$before" -ne "$after" ]; then
    echo "E2E FAIL: temp entries newer than the marker $before -> $after" >&2
    new_entries | sed -n '1,10p' >&2
    exit 1
fi
[ "$failed" -eq 0 ] || exit 1
echo "E2E OK (temp entries newer than the marker $before -> $after)"
