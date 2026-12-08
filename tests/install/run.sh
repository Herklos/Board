#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
installer="$root/install.sh"
runner="${BASH}"
real_home="${HOME:?}"
work=$(mktemp -d "${TMPDIR:-/tmp}/hboard-install-test.XXXXXX")
work=$(cd "$work" && pwd -P)
pid=''
case_count=0

home_counts() {
    local path
    for path in .local Library/LaunchAgents .config/systemd .codex; do
        printf '%s ' "$path"
        if [[ -d "$real_home/$path" ]]; then
            find "$real_home/$path" -name "*hboard*" -print | wc -l
        else
            printf 'absent\n'
        fi
    done
}

cleanup() {
    local code=$?
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    home_counts > "$work/after"
    if cmp -s "$work/before" "$work/after"; then
        printf 'Real HOME entry counts before and after (identical)\n'
        cat "$work/after"
    else
        diff -u "$work/before" "$work/after" || true
        code=1
    fi
    if [[ "$code" -ne 0 ]]; then
        printf 'FAIL after %s completed cases\n' "$case_count" >&2
        if [[ -f "$work/output" ]]; then cat "$work/output" >&2; fi
    fi
    rm -rf "$work"
    exit "$code"
}

home_counts > "$work/before"
trap cleanup EXIT
export HOME="$work/home" TMPDIR="$work/tmp" XDG_DATA_HOME="$work/data"
export CODEX_HOME="$HOME/custom-codex"
export PATH="$work/shims:/usr/bin:/bin"
export SHIM_LOG="$work/shims.log" SERVICE_STATE="$work/service-active"
export TEST_OS=Darwin
mkdir -p "$HOME" "$TMPDIR" "$work/shims" "$work/releases/releases/download"
mkdir -p "$work/staging/crates/hboard"
cp -R "$root/scripts" "$root/packaging" "$root/docs" "$root/README.md" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$work/staging/"

cat > "$work/shims/uname" <<'SHIM'
#!/bin/bash
printf 'uname %s\n' "$*" >> "$SHIM_LOG"
case "$1" in -s) printf '%s\n' "$TEST_OS" ;; -m) echo arm64 ;; *) exit 20 ;; esac
SHIM
cat > "$work/shims/launchctl" <<'SHIM'
#!/bin/bash
printf 'launchctl %s\n' "$*" >> "$SHIM_LOG"
case "$1" in
    print) test -f "$SERVICE_STATE" ;;
    bootout) rm -f "$SERVICE_STATE" ;;
    bootstrap) touch "$SERVICE_STATE" ;;
    *) exit 20 ;;
esac
SHIM
cat > "$work/shims/systemctl" <<'SHIM'
#!/bin/bash
printf 'systemctl %s\n' "$*" >> "$SHIM_LOG"
test "$1" = --user || exit 20
case "$2" in
    is-active) test -f "$SERVICE_STATE" ;;
    stop|disable) rm -f "$SERVICE_STATE" ;;
    start|enable) touch "$SERVICE_STATE" ;;
    daemon-reload) ;;
    *) exit 20 ;;
esac
SHIM
cat > "$work/shims/gh" <<'SHIM'
#!/bin/bash
printf 'gh %s %s %s %s\n' "$1" "$2" "$4" "$5" >> "$SHIM_LOG"
[[ "$1 $2 $4 $5" == 'attestation verify --repo Herklos/Board' && -f "$3" ]] || exit 20
[[ "${TEST_GH_FAIL:-0}" == 0 ]]
SHIM
cat > "$work/shims/xattr" <<'SHIM'
#!/bin/bash
[[ "$#" -eq 3 && "$1 $2" == '-d com.apple.quarantine' && -x "$3" ]] || exit 20
printf 'xattr %s\n' "${3##*/}" >> "$SHIM_LOG"
SHIM
cat > "$work/shims/curl" <<'SHIM'
#!/bin/bash
for url; do :; done
case "$url" in
    "$HBOARD_URL"|"$HBOARD_URL/"*) ;;
    *) printf 'Unexpected network request: %s\n' "$url" >&2; exit 20 ;;
esac
exec /usr/bin/curl --noproxy '*' "$@"
SHIM
chmod +x "$work/shims/"*

python3 "$root/tests/install/server.py" "$work/releases" "$work/address" &
pid=$!
for _ in {1..100}; do
    if [[ -s "$work/address" ]]; then break; fi
    kill -0 "$pid"
    sleep 0.05
done
export HBOARD_RELEASE_BASE HBOARD_URL
HBOARD_RELEASE_BASE=$(cat "$work/address")
HBOARD_URL=$HBOARD_RELEASE_BASE

stage_release() {
    local version="$1" os="$2" executable
    local output="$work/releases/releases/download/v$version"
    mkdir -p "$output" "$work/fake-bins"
    printf 'version = "%s"\n' "$version" > "$work/staging/crates/hboard/Cargo.toml"
    for executable in hboard hboard-runner; do
        {
            printf '#!/bin/bash\nname=%s\nversion=%s\n' "$executable" "$version"
            cat <<'BIN'
set -eu
case "$1" in
    --version) printf '%s %s (f00dbab, schema 21)\n' "$name" "$version" ;;
    backup)
        [[ "${TEST_BACKUP_FAIL:-0}" == 0 ]] || exit 21
        [[ "$name $2 $3" == 'hboard --all --out' && -d "${4%/*}" ]] || exit 20
        mkdir "$4"
        cp "$HOME/.hboard/board.db" "$4/board.db"
        ;;
    *) exit 20 ;;
esac
BIN
        } > "$work/fake-bins/$executable"
        chmod +x "$work/fake-bins/$executable"
    done
    TEST_OS="$os" "$runner" "$work/staging/scripts/release.sh" --stage "$work/fake-bins" "$output"
}

pass() { case_count=$((case_count + 1)); printf 'ok %s - %s\n' "$case_count" "$*"; }
latest() { printf '%s\n' "$1" > "$work/releases/latest"; }
run() { "$runner" "$installer" "$@" > "$work/output" 2>&1; }
reject() {
    local message="$1"
    shift
    if run "$@"; then printf 'Expected failure: %s\n' "$*" >&2; return 1; fi
    grep -Fq -- "$message" "$work/output"
}
version_is() { [[ "$("$1" --version)" == "$2 $3 (f00dbab, schema 21)" ]]; }
sum() { shasum -a 256 "$@"; }

stage_release 1.0.0 Darwin
stage_release 2.0.0 Darwin
stage_release 3.0.0 Linux
latest 1.0.0
bin="$HOME/.local/bin"
manifest="$XDG_DATA_HOME/hboard/install.manifest"
daemon="$HOME/.hboard"
unit="$HOME/Library/LaunchAgents/dev.hboard.daemon.plist"
project="$work/project with spaces"
mirror="$work/mirror"
mkdir -p "$project/.hboard/harness" "$mirror" "$HOME/.cargo/bin" "$CODEX_HOME"

run
version_is "$bin/hboard" hboard 1.0.0
version_is "$bin/hboard-runner" hboard-runner 1.0.0
grep -qx 'version=1.0.0' "$manifest"
grep -Fq 'to PATH' "$work/output"
grep -qx 'xattr new-hboard' "$SHIM_LOG"
grep -qx 'xattr new-hboard-runner' "$SHIM_LOG"
pass 'clean install clears macOS quarantine on both binaries'

mkdir -p "$daemon"
cat > "$daemon/daemon.yaml" <<YAML
projects:
  - name: default
    repo_path: "$project"
backup:
  target: "$mirror"
YAML
printf 'database\n' > "$daemon/board.db"
printf 'role env\n' > "$daemon/role.env"
sum "$daemon/daemon.yaml" "$daemon/board.db" "$daemon/role.env" > "$work/data.before"
run
grep -Fq 'Already installed' "$work/output"
[[ ! -e "$bin/hboard.prev" && ! -e "$daemon/backups" ]]
pass 'second install is a no-op'

latest 2.0.0
export TEST_BACKUP_FAIL=1
reject 'backup failed' update
unset TEST_BACKUP_FAIL
version_is "$bin/hboard" hboard 1.0.0
pass 'backup failure aborts before swap'
run update
version_is "$bin/hboard" hboard 2.0.0
version_is "$bin/hboard-runner" hboard-runner 2.0.0
version_is "$bin/hboard.prev" hboard 1.0.0
version_is "$bin/hboard-runner.prev" hboard-runner 1.0.0
backup_files=("$daemon"/backups/????????T??????Z/board.db)
[[ "${#backup_files[@]}" -eq 1 ]]
cmp "$daemon/board.db" "${backup_files[0]}"
shasum -a 256 -c "$work/data.before"
pass 'update keeps v1 pair and backs up without changing data'

latest 1.0.0
reject 'downgrade' update
version_is "$bin/hboard" hboard 2.0.0
TEST_BACKUP_FAIL=1 run update --version 1.0.0 --no-backup
version_is "$bin/hboard" hboard 1.0.0
pass 'implicit downgrade refused, explicit downgrade accepted'

release="$work/releases/releases/download/v2.0.0"
archive=hboard-2.0.0-darwin-arm64.tar.gz
sum "$bin/hboard" "$bin/hboard-runner" "$bin/hboard.prev" "$bin/hboard-runner.prev" "$manifest" > "$work/install.before"
cp "$release/SHA256SUMS" "$work/original-sums"
printf '%064d  %s\n' 0 "$archive" > "$release/SHA256SUMS"
reject 'checksum mismatch' update --version 2.0.0
shasum -a 256 -c "$work/install.before"
pass 'bad outer checksum leaves installation intact'
cp "$release/$archive" "$work/original-archive"
head -c 100 "$work/original-archive" > "$release/$archive"
(cd "$release" && sum "$archive" > SHA256SUMS)
reject 'cannot read archive' update --version 2.0.0
shasum -a 256 -c "$work/install.before"
mv "$work/original-archive" "$release/$archive"
mv "$work/original-sums" "$release/SHA256SUMS"
pass 'truncated archive with a matching checksum is rejected'

bundle=${archive%.tar.gz}
mkdir "$work/corrupt"
tar -xzf "$release/$archive" -C "$work/corrupt"
printf '\n# corruption\n' >> "$work/corrupt/$bundle/bin/hboard"
cp "$release/$archive" "$work/original-archive"
cp "$release/SHA256SUMS" "$work/original-sums"
COPYFILE_DISABLE=1 tar -czf "$release/$archive" -C "$work/corrupt" "$bundle"
(cd "$release" && sum "$archive" > SHA256SUMS)
reject 'checksum mismatch' update --version 2.0.0
shasum -a 256 -c "$work/install.before"
runner_file="$work/corrupt/$bundle/bin/hboard-runner"
sed 's/f00dbab/abc1234/' "$runner_file" > "$runner_file.new"
cat "$runner_file.new" > "$runner_file"
rm "$runner_file.new"
(
    cd "$work/corrupt/$bundle"
    paths=$(awk '{ print $2 }' SHA256SUMS)
    while IFS= read -r path; do sum "$path"; done <<< "$paths" > SHA256SUMS
)
COPYFILE_DISABLE=1 tar -czf "$release/$archive" -C "$work/corrupt" "$bundle"
(cd "$release" && sum "$archive" > SHA256SUMS)
reject 'build identities do not match' update --version 2.0.0
shasum -a 256 -c "$work/install.before"
mv "$work/original-archive" "$release/$archive"
mv "$work/original-sums" "$release/SHA256SUMS"
pass 'internal checksum and binary identity mismatch are rejected'
HBOARD_INSTALL_ARCH=x86_64 reject 'expected one release asset' update
pass 'missing architecture'

run rollback
version_is "$bin/hboard" hboard 2.0.0
version_is "$bin/hboard-runner" hboard-runner 2.0.0
grep -Fq 'Migrated databases' "$work/output"
pass 'rollback restores a pair and warns about migrations'

# Stage the pre-curl offline installer, which rejects --service-only.
if grep -q -- --service-only "$work/staging/scripts/install.sh"; then exit 1; fi
tar -xOf "$release/$archive" "$bundle/install.sh" > "$work/archive-installer"
cmp "$work/staging/scripts/install.sh" "$work/archive-installer"

sum "$bin/hboard" "$bin/hboard-runner" "$manifest" > "$work/service.before"
reject 'it is the daemon home' update --version 1.0.0 --service --project-dir "$HOME"
shasum -a 256 -c "$work/service.before"
[[ ! -e "$unit" && ! -e "$SERVICE_STATE" ]]
pass 'invalid service project leaves the installation intact'

run update --version 2.0.0 --force --no-backup --service --project-dir "$project"
grep -qx 'update 2.0.0' "$work/output"
version_is "$bin/hboard.prev" hboard 2.0.0
version_is "$bin/hboard-runner.prev" hboard-runner 2.0.0
grep -Fq "$project" "$unit"
grep -q '^launchctl bootstrap ' "$SHIM_LOG"
[[ -f "$unit" && -f "$SERVICE_STATE" ]]
[[ "$(cat "$manifest")" == *"unit=$unit"* ]]
run update --version 1.0.0 --no-backup --service --project-dir "$project"
version_is "$bin/hboard" hboard 1.0.0
version_is "$bin/hboard-runner" hboard-runner 1.0.0
grep -q '^launchctl bootout ' "$SHIM_LOG"
[[ -f "$SERVICE_STATE" ]]
pass 'legacy macOS archive supports forced same-version update and service restart'

run uninstall
[[ ! -e "$bin/hboard" && ! -e "$bin/hboard.prev" && ! -e "$unit" && ! -e "$manifest" ]]
shasum -a 256 -c "$work/data.before"
pass 'uninstall removes binaries and service and keeps data'

TEST_OS=Linux run install --version 3.0.0 --service --project-dir "$project"
grep -qx 'systemctl --user enable --now hboard.service' "$SHIM_LOG"
TEST_OS=Linux run uninstall
grep -qx 'systemctl --user disable --now hboard.service' "$SHIM_LOG"
pass 'legacy Linux archive supports service install and uninstall'

printf '%s\n' "$HBOARD_URL" > "$daemon/daemon.addr"
run install --version 2.0.0
grep -Fxq "Restart the daemon with $bin/hboard restart." "$work/output"
[[ ! -e "$SERVICE_STATE" ]]
rm "$daemon/daemon.addr"
run uninstall
pass 'manual daemon prompts for restart'

run install --service --project-dir "$project"
cp "$unit" "$unit.bak"
printf 'profile\n' > "$CODEX_HOME/hboard-example.config.toml"
printf '{"other": 1, "hboard": 2}\n' > "$CODEX_HOME/hooks.json"
printf 'cargo\n' > "$HOME/.cargo/bin/hboard"
printf 'project\n' > "$project/.hboard/project"
printf 'harness\n' > "$project/.hboard/harness/env"
printf 'mirror\n' > "$mirror/board.db"
sum "$CODEX_HOME/hooks.json" "$HOME/.cargo/bin/hboard" "$project/.hboard/project" \
    "$project/.hboard/harness/env" "$mirror/board.db" > "$work/preserve"
sum "$daemon/daemon.yaml" "$daemon/board.db" "$unit" "$unit.bak" "$bin/hboard" "$manifest" \
    "$CODEX_HOME/hboard-example.config.toml" > "$work/purge.before"
run uninstall --purge --dry-run
grep -Fq 'SERA SUPPRIMÉ' "$work/output"
grep -Fq 'JAMAIS TOUCHÉ' "$work/output"
grep -Fq "$project/.hboard/harness/" "$work/output"
grep -Fq "$mirror" "$work/output"
grep -Fq "$CODEX_HOME/hooks.json" "$work/output"
shasum -a 256 -c "$work/purge.before"
[[ -f "$SERVICE_STATE" ]]
pass 'dry-run displays the purge plan and makes no changes'

# With a FIFO as the test terminal, check the tree while the answer is pending.
mkfifo "$work/tty"
HBOARD_INSTALL_TTY="$work/tty" run uninstall --purge &
purge_pid=$!
exec 3> "$work/tty"
shasum -a 256 -c "$work/purge.before"
[[ -f "$SERVICE_STATE" ]]
printf 'Purge\n' >&3
exec 3>&-
if wait "$purge_pid"; then exit 1; fi
grep -Fq 'purge cancelled' "$work/output"
shasum -a 256 -c "$work/purge.before"
pass 'pending and incorrect confirmation preserve all files'

HBOARD_INSTALL_TTY='' reject 'requires --purge --yes' uninstall --purge
HOME='' reject 'HOME must be' uninstall --purge --yes
HOME=/ reject 'refusing HOME=/' uninstall --purge --yes
pass 'noninteractive purge and unsafe HOME are refused'

mv "$daemon" "$work/real-daemon"
ln -s "$work/real-daemon" "$daemon"
reject 'symbolic link' uninstall --purge --yes
[[ -f "$daemon/daemon.yaml" ]]
rm "$daemon"
mv "$work/real-daemon" "$daemon"
pass 'symlinked daemon home is refused'

printf '%s\n' "$HBOARD_URL" > "$daemon/daemon.addr"
reject 'daemon still answers' uninstall --purge --yes
shasum -a 256 -c "$work/purge.before"
reject 'daemon still answers' uninstall
rm "$daemon/daemon.addr"
pass 'loopback daemon blocks purge and uninstall'

printf 'purge\n' > "$work/confirm"
HBOARD_INSTALL_TTY="$work/confirm" run uninstall --purge
[[ ! -e "$daemon" && ! -e "$bin/hboard" && ! -e "$bin/hboard-runner" && ! -e "$unit" &&
   ! -e "$unit.bak" && ! -e "$manifest" && ! -e "$CODEX_HOME/hboard-example.config.toml" ]]
shasum -a 256 -c "$work/preserve"
pass 'exact confirmation purges only planned files'

mkdir -p "$daemon/backups"
printf 'marker\n' > "$daemon/tokens.db"
printf 'backup\n' > "$daemon/backups/snapshot"
printf 'hidden data\n' > "$daemon/.hidden"
run uninstall --purge --yes --keep-backups
[[ "$(cat "$daemon/backups/snapshot")" == backup && ! -e "$daemon/tokens.db" && ! -e "$daemon/.hidden" ]]
pass 'keep-backups preserves the backup directory'
reject 'requires daemon.yaml or tokens.db' uninstall --purge --yes
pass 'purge requires a daemon marker'

rm -rf "$daemon"
run install --version 2.0.0
[[ -e "$bin/hboard" && ! -e "$daemon" ]]
run uninstall --purge --yes
[[ ! -e "$daemon" && ! -e "$bin/hboard" && ! -e "$manifest" && ! -e "$(dirname "$manifest")" ]]
pass 'purge succeeds when there is no daemon home and leaves no empty manifest directory'

cat "$installer" | "$runner" -s -- install --version 2.0.0 > "$work/output" 2>&1
version_is "$bin/hboard" hboard 2.0.0
pass 'installer works from stdin'

run uninstall
alt_prefix="$HOME/custom prefix"
run install --version 2.0.0 --prefix "$alt_prefix"
version_is "$alt_prefix/bin/hboard" hboard 2.0.0
run uninstall
[[ ! -e "$alt_prefix/bin/hboard" && ! -e "$manifest" ]]
pass 'uninstall uses the prefix recorded in the manifest'

HBOARD_RELEASE_BASE=http://example.invalid reject 'must use HTTPS' install
reject 'Download and unpack the archive manually' install --version 9.0.0
pass 'non-loopback HTTP refusal and 404 manual instructions'

run update --verify-attestation --version 2.0.0
grep -qx 'gh attestation verify --repo Herklos/Board' "$SHIM_LOG"
export TEST_GH_FAIL=1
reject 'attestation verification failed' install --verify-attestation
unset TEST_GH_FAIL
mv "$work/shims/gh" "$work/gh"
reject 'requires gh' install --verify-attestation
pass 'attestation succeeds, fails closed, and requires gh'

grep -qx 'uname -s' "$SHIM_LOG"
grep -qx 'uname -m' "$SHIM_LOG"
printf '%s cases, 0 failures (%s)\n' "$case_count" "$BASH_VERSION"
