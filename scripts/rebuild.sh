#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
source "$ROOT/scripts/packaging-common.sh"

mode=replace
prefix="$HOME/.local"
explicit_prefix=false
dry=false force=false start=false keep=false
while (($#)); do
    case "$1" in
        --sandbox|--rollback)
            [[ "$mode" == replace ]] || die "rebuild: choose one mode"
            mode=${1#--} ;;
        --dry-run) dry=true ;;
        --force-ui) force=true ;;
        --start) start=true ;;
        --keep) keep=true ;;
        --prefix)
            (($# >= 2)) && [[ -n "$2" ]] || die "rebuild: --prefix needs a path"
            prefix=$2; explicit_prefix=true; shift ;;
        --help)
            echo "Usage: bash scripts/rebuild.sh [--sandbox [--keep] | --rollback] [--dry-run] [--prefix DIR] [--force-ui] [--start]"
            exit 0 ;;
        *) die "rebuild: unknown argument $1" ;;
    esac
    shift
done
refuse_root rebuild
if [[ "$mode" != sandbox && "$(uname -s)" == Darwin ]]; then
    if job=$(launchctl print "gui/$(id -u)/dev.hboard.daemon" 2>/dev/null); then
        service_bin=$(awk '/^[[:space:]]*arguments = \{/ { getline; sub(/^[[:space:]]+/, ""); print; exit }' <<<"$job")
        [[ "$service_bin" == /*/bin/hboard ]] || die 'rebuild: cannot identify the loaded launchd executable'
        if $explicit_prefix; then
            [[ "$(expand_prefix "$prefix")/bin/hboard" == "$service_bin" ]] ||
                die "rebuild: launchd runs $service_bin, which does not match --prefix"
        else
            prefix=${service_bin%/bin/hboard}
        fi
    elif ! $explicit_prefix && [[ -d "$HOME/.hboard" ]]; then
        die 'rebuild: launchd service is not loaded; pass --prefix for the installed daemon'
    fi
fi
prefix=$(expand_prefix "$prefix")
cd "$ROOT"
unset HBOARD_URL HBOARD_APP_DIR
bin="$prefix/bin/hboard"
runner="$prefix/bin/hboard-runner"
built="$ROOT/target/release/hboard"
built_runner="$ROOT/target/release/hboard-runner"
if [[ "$mode" != rollback ]]; then
    if [[ -z "${BUN:-}" ]]; then
        BUN="$HOME/.bun-1.4.2/bin/bun"
        [[ -x "$BUN" ]] || BUN=$(command -v bun || true)
    fi
    [[ -n "$BUN" && "$("$BUN" --version 2>/dev/null)" == 1.4.2 ]] || die \
        "rebuild: Bun 1.4.2 required. Set BUN to the Bun executable if it is installed outside the default locations."
    export BUN
    command -v cargo >/dev/null || die "rebuild: cargo not found"
    command -v git >/dev/null || die "rebuild: git not found"
fi
if [[ "$mode" != sandbox ]]; then
    shadow=$(command -v hboard || true)
    if [[ -n "$shadow" && "$shadow" != "$bin" ]]; then
        echo "rebuild: PATH resolves hboard to $shadow; using $bin explicitly" >&2
    fi
    if [[ "$mode" == rollback ]]; then
        [[ -x "$bin.prev" && -x "$runner.prev" ]] || die "rebuild: no complete rollback pair"
    elif [[ -d "$HOME/.hboard" && ! -x "$bin" ]]; then
        die "rebuild: no executable $bin; pass --prefix for the installed daemon"
    fi
fi
if $dry; then
    case "$mode" in
        rollback) printf 'Would restore %s.prev and %s.prev, restart, and verify\n' "$bin" "$runner" ;;
        *)
            printf '%s\n' 'Would check Exact pin and UI inputs, set up and build UI as needed' \
                'Would cargo build --release --locked --offline -p hboard --bins and prove the embedded UI'
            if [[ "$mode" == sandbox ]]; then
                echo 'Would start a demo in a temporary HOME on port 0 and clean it up'
            else
                printf 'Would back up the daemon stores, retain five sets, swap %s and its runner sibling by rename, restart if running, and verify\n' "$bin"
            fi ;;
    esac
    exit 0
fi

if [[ "$mode" != rollback ]]; then
    pin=$(tr -d '[:space:]' < app/exact.pin)
    if [[ "$(git -C app/.exact rev-parse HEAD 2>/dev/null || true)" != "$pin" ]]; then
        bash app/scripts/setup.sh
    fi
    sum() {
        if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"
        else shasum -a 256 "$@"; fi
    }
    inputs=$(git ls-files -z -- app | xargs -0 bash -c '
        for file do
            if [[ -f "$file" ]]; then
                if command -v sha256sum >/dev/null 2>&1; then sha256sum "$file"
                else shasum -a 256 "$file"; fi
            else printf "missing %s\n" "$file"; fi
        done
    ' | sum)
    stamp=app/.work/rebuild-ui.sha256
    if $force || [[ ! -f app/dist/index.html || ! -f "$stamp" || "$(<"$stamp")" != "$inputs" ]]; then
        CARGO_NET_OFFLINE=true bash app/scripts/build.sh
        mkdir -p app/.work
        printf '%s\n' "$inputs" >"$stamp"
        echo "UI rebuilt"
    else
        echo "UI up to date"
    fi
    HBOARD_REBUILD_GIT=$( { git rev-parse HEAD; git status --porcelain; } | sum )
    export HBOARD_REBUILD_GIT
    cargo build --release --locked --offline -p hboard --bins
    prove_embedded "$built"
fi

if [[ "$mode" == sandbox ]]; then
    verify_binary_pair "$built" "$built_runner"
    work=$(mktemp -d "${TMPDIR:-/tmp}/hboard-rehearsal-XXXXXX")
    export HOME="$work/home" PATH="$ROOT/target/release:$PATH"
    unset HBOARD_TOKEN
    cd "$work"
    cleanup() {
        "$built" stop >/dev/null 2>&1 || true
        if ! $keep; then rm -rf "$work"; fi
    }
    trap cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    mkdir -p "$HOME/.hboard/default"
    "$built" init
    "$built" validate
    cat >"$HOME/.hboard/daemon.yaml" <<EOF
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $work
    trunk: main
    adapter: sqlite
    db_path: $HOME/.hboard/default/board.db
EOF
    "$built" up
    "$built" file --kind task --title 'Demo: ping endpoint' --criterion '[test] GET /ping returns 200' --workflow coding-task
    printf 'Demo URL: %s/app/\nSign-in secret: %s/.hboard/ui-secret\n' "$(tr -d '[:space:]' < "$HOME/.hboard/daemon.addr")" "$HOME"
    read -r -p 'Press Enter or Ctrl-C to stop the demo: ' || true
    exit 0
fi

backup_root="$HOME/.hboard/backups"
rollback=(bash "$ROOT/scripts/rebuild.sh" --rollback --prefix "$prefix")
running=false
if daemon_for_this_home "$prefix"; then running=true; fi
sets() {
    local set
    for set in "$backup_root"/????????T??????Z; do
        [[ ! -L "$set" && -f "$set/manifest.json" ]] || continue
        [[ "${set##*/}" =~ ^[0-9]{8}T[0-9]{6}Z$ ]] && printf '%s\n' "$set"
    done
    return 0
}
backup=none
if [[ "$mode" == rollback ]]; then
    verify_binary_pair "$bin.prev" "$runner.prev"
    mv -f "$runner.prev" "$runner"
    mv -f "$bin.prev" "$bin"
    if ! "$bin" restart; then
        latest=$(sets | LC_ALL=C sort | tail -n 1)
        if [[ -n "$latest" ]]; then
            echo "Rollback restart failed. If the schema is too new, stop the daemon and review these project restores:"
            for file in "$latest"/*.db; do
                [[ -f "$file" && "${file##*/}" != devices.db ]] || continue
                project=${file##*/}
                printf '%q restore --project %q --from %q\n' "$bin" "${project%.db}" "$file"
            done
        fi
        exit 1
    fi
else
    if [[ -d "$HOME/.hboard" ]]; then
        mkdir -p "$backup_root"
        backup="$backup_root/$(date -u +%Y%m%dT%H%M%SZ)"
        "$built" backup --all --out "$backup"
        sets | LC_ALL=C sort -r | awk 'NR > 5' | while IFS= read -r old; do rm -rf "$old"; done
    else
        echo "No daemon home; backup skipped"
    fi
    mkdir -p "$prefix/bin"
    verify_binary_pair "$built" "$built_runner"
    [[ ! -e "$bin.new" && ! -L "$bin.new" ]] || die "rebuild: remove stale $bin.new first"
    for pending in "$runner.new" "$bin.prev.new" "$runner.prev.new"; do
        [[ ! -e "$pending" && ! -L "$pending" ]] || die "rebuild: remove stale $pending first"
    done
    cp -p "$built_runner" "$runner.new"
    cp -p "$built" "$bin.new"
    if [[ -x "$bin" && -x "$runner" ]]; then
        cp -p "$runner" "$runner.prev.new"
        cp -p "$bin" "$bin.prev.new"
        mv -f "$runner.prev.new" "$runner.prev"
        mv -f "$bin.prev.new" "$bin.prev"
    else
        rm -f "$bin.prev" "$runner.prev"
    fi
    mv -f "$runner.new" "$runner"
    mv -f "$bin.new" "$bin"
    printf 'Rollback: '; printf '%q ' "${rollback[@]}"; printf '\n'
    if $running || $start; then
        "$bin" restart
    else
        echo 'No daemon running; not starting (use --start)'
    fi
fi

verify_binary_pair "$bin" "$runner"
version=$("$bin" --version)
printf '\nRebuild summary\nInstalled: %s\nBackup: %s\n' "$version" "$backup"
if [[ "$mode" == rollback ]] || $running || $start; then
    status=$("$bin" status --json)
    printf 'Daemon status: %s\n' "$status"
    require_dist_source "$(app_source_from_json <<<"$status")"
    if [[ "$status" =~ \"commit\"[[:space:]]*:[[:space:]]*\"([^\"]+)\" ]]; then
        [[ "$version" == *"${BASH_REMATCH[1]}"* ]] || die 'rebuild: daemon commit differs from installed binary'
    else
        die 'rebuild: status has no commit'
    fi
fi
if "$bin" doctor; then
    echo 'Doctor result: passed'
else
    code=$?
    printf 'Doctor result: failed (exit %s)\n' "$code"
    exit "$code"
fi
