#!/usr/bin/env bash
# Shared helpers for scripts/release.sh, scripts/install.sh, and scripts/uninstall.sh.
# Sourced. A caller that enables set -e still stops when a helper returns non-zero
# outside an if.

die() {
    echo "$*" >&2
    exit 1
}

refuse_root() {
    if [[ "$(id -u)" -eq 0 ]]; then
        die "$*: user-level only. Do not run as root and do not use sudo."
    fi
}

os_name() {
    uname -s | tr '[:upper:]' '[:lower:]'
}

arch_name() {
    uname -m
}

package_version() {
    local file="$1"
    local line
    line=$(awk '/^version[[:space:]]*=/ { print; exit }' "$file")
    line=${line#*=}
    line=${line//\"/}
    line=${line// /}
    [[ -n "$line" ]] || die "release: no version in $file"
    printf '%s\n' "$line"
}

artifact_base() {
    local version="$1"
    printf 'hboard-%s-%s-%s\n' "$version" "$(os_name)" "$(arch_name)"
}

reject_odd_path() {
    local label="$1" value="$2"
    case "$value" in
        *$'\n'*|*'&'*|*'<'*|*'>'*|*'|'* )
            die "$label contains a character the unit file cannot quote safely"
            ;;
    esac
}

app_source_from_json() {
    local json
    json=$(cat)
    if [[ "$json" =~ \"source\"[[:space:]]*:[[:space:]]*\"([^\"]+)\" ]]; then
        printf '%s\n' "${BASH_REMATCH[1]}"
        return 0
    fi
    return 1
}

require_dist_source() {
    local source="$1"
    if [[ "$source" == "dist" ]]; then
        return 0
    fi
    echo "release: app.source is ${source:-missing}. A placeholder build is not a release. Build the UI with bash app/scripts/setup.sh and bash app/scripts/build.sh, then cargo build --release --locked." >&2
    return 1
}

sha256_check_file() {
    local sums="$1"
    local dir
    dir=$(cd "$(dirname "$sums")" && pwd)
    local base
    base=$(basename "$sums")
    (
        cd "$dir"
        if command -v sha256sum >/dev/null 2>&1; then
            sha256sum -c "$base"
        else
            shasum -a 256 -c "$base"
        fi
    )
}

write_tree_sums() {
    local root="$1"
    [[ -d "$root" ]] || die "release: missing tree $root"
    local tmp
    tmp=$(mktemp)
    (
        cd "$root"
        # shellcheck disable=SC2012
        find . -type f ! -name SHA256SUMS -print | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r file; do
            if command -v sha256sum >/dev/null 2>&1; then
                sha256sum "$file"
            else
                shasum -a 256 "$file"
            fi
        done
    ) >"$tmp"
    mv "$tmp" "$root/SHA256SUMS"
}

write_one_sum() {
    local file="$1" dest="$2"
    local dir base
    dir=$(cd "$(dirname "$file")" && pwd)
    base=$(basename "$file")
    (
        cd "$dir"
        if command -v sha256sum >/dev/null 2>&1; then
            sha256sum "$base"
        else
            shasum -a 256 "$base"
        fi
    ) >"$dest"
}

# True when dir is the daemon home, or dir/.hboard is that home.
# Same rule as hboard::first_run::cwd_is_daemon_home, for an explicit directory.
is_daemon_home_dir() {
    local dir="$1"
    local home="${HOME:?HOME is required}"
    [[ -d "$dir" ]] || return 1
    local cdir chome
    cdir=$(cd "$dir" && pwd -P)
    chome=$(cd "$home" && pwd -P)
    if [[ "$cdir" == "$chome" ]]; then
        return 0
    fi
    local marker="$dir/.hboard"
    if [[ -d "$marker" && -d "$home/.hboard" ]]; then
        if [[ "$(cd "$marker" && pwd -P)" == "$(cd "$home/.hboard" && pwd -P)" ]]; then
            return 0
        fi
    fi
    if [[ -f "$marker/daemon.yaml" || -f "$marker/devices.db" || -f "$marker/tokens.db" ]]; then
        return 0
    fi
    return 1
}

render_unit() {
    local src="$1" dest="$2" prefix="$3" project="$4" home="$5"
    reject_odd_path prefix "$prefix"
    reject_odd_path project "$project"
    reject_odd_path home "$home"
    local tmp
    tmp=$(mktemp)
    awk -v p="$prefix" -v d="$project" -v h="$home" '
        {
            gsub(/@PREFIX@/, p)
            gsub(/@PROJECT_DIR@/, d)
            gsub(/@HOME@/, h)
            print
        }
    ' "$src" >"$tmp"
    mv "$tmp" "$dest"
}

abs_existing_dir() {
    local dir="$1"
    [[ -d "$dir" ]] || die "not a directory: $dir"
    (cd "$dir" && pwd -P)
}

listen_from_yaml() {
    local file="$1"
    [[ -f "$file" ]] || return 1
    awk '/^listen:[[:space:]]*/ { sub(/^listen:[[:space:]]*/, ""); print; exit }' "$file"
}

tcp_open() {
    local host="$1" port="$2"
    if [[ -z "$port" || "$port" == "0" ]]; then
        return 1
    fi
    if command -v nc >/dev/null 2>&1; then
        if nc -z -G 1 "$host" "$port" >/dev/null 2>&1; then
            return 0
        fi
        if nc -z -w 1 "$host" "$port" >/dev/null 2>&1; then
            return 0
        fi
        return 1
    fi
    if command -v python3 >/dev/null 2>&1; then
        python3 -c 'import socket,sys
try:
    socket.create_connection((sys.argv[1], int(sys.argv[2])), 0.3).close()
except Exception:
    sys.exit(1)' "$host" "$port"
        return
    fi
    return 1
}

shell_kind() {
    if [[ "${HBOARD_INSTALL_SHELL:-}" == "fish" ]]; then
        printf 'fish\n'
        return
    fi
    local base
    base=$(basename "${SHELL:-bash}")
    if [[ "$base" == "fish" ]]; then
        printf 'fish\n'
    else
        printf 'bash\n'
    fi
}

unit_template() {
    local root="$1"
    case "$(uname -s)" in
        Darwin) printf '%s\n' "$root/packaging/dev.hboard.daemon.plist" ;;
        Linux) printf '%s\n' "$root/packaging/hboard.service" ;;
        *) die "unsupported OS $(uname -s). Builds and installs are host-only." ;;
    esac
}

unit_dest() {
    local home="$1"
    case "$(uname -s)" in
        Darwin) printf '%s\n' "$home/Library/LaunchAgents/dev.hboard.daemon.plist" ;;
        Linux) printf '%s\n' "$home/.config/systemd/user/hboard.service" ;;
        *) die "unsupported OS $(uname -s). Builds and installs are host-only." ;;
    esac
}

# `~` and a relative path become absolute. The unit file stores the result.
expand_prefix() {
    local prefix="$1"
    if [[ "$prefix" == "~" ]]; then
        printf '%s\n' "$HOME"
        return
    fi
    if [[ "$prefix" == "~/"* ]]; then
        printf '%s\n' "$HOME/${prefix:2}"
        return
    fi
    case "$prefix" in
        /*) printf '%s\n' "${prefix%/}" ;;
        *) printf '%s\n' "$(pwd)/${prefix%/}" ;;
    esac
}

# Compare the build identities of bin/hboard and bin/hboard-runner.
verify_binary_pair() {
    local board runner identity version
    board=$("$1" --version) || die "packaging: cannot read version from $1"
    runner=$("$2" --version) || die "packaging: cannot read version from $2"
    identity=${board#hboard }
    version=${identity%% *}
    [[ "$board" == "hboard $identity" && -n "$version" &&
       "$runner" == "hboard-runner $identity" && "$version" == "${3:-$version}" ]] ||
        die "packaging: hboard and hboard-runner versions do not match"
}

# True when this HOME's daemon.addr answers `hboard status --url`.
# HBOARD_URL is not consulted. The probe uses only prefix/bin/hboard.
daemon_for_this_home() {
    local prefix="$1"
    local addr_file="${HOME:?HOME is required}/.hboard/daemon.addr"
    local addr bin
    [[ -f "$addr_file" ]] || return 1
    addr=$(tr -d '[:space:]' < "$addr_file")
    [[ -n "$addr" ]] || return 1
    bin="$prefix/bin/hboard"
    [[ -x "$bin" ]] || return 1
    if env -u HBOARD_URL "$bin" status --json --url "$addr" >/dev/null 2>&1; then
        return 0
    fi
    return 1
}

prove_embedded() {
    local bin="$1"
    [[ -n "$bin" && -x "$bin" ]] || die "release: --prove-binary needs an executable"
    if [[ "$bin" != /* ]]; then
        bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
    fi
    local work
    work=$(mktemp -d "${TMPDIR:-/tmp}/hboard-prove-XXXXXX")
    # Subshell so the EXIT trap fires when this proof ends, including on failure.
    # macOS bash 3.2 has no RETURN trap. Do not use `local` in the subshell.
    (
        pid=""
        cleanup() {
            status=$?
            if [[ -n "${pid:-}" ]]; then
                kill "$pid" 2>/dev/null || true
                wait "$pid" 2>/dev/null || true
            fi
            rm -rf "$work"
            exit "$status"
        }
        trap cleanup EXIT
        export HOME="$work/home"
        unset HBOARD_URL || true
        mkdir -p "$HOME/.hboard/default" "$work/project"
        cat > "$HOME/.hboard/daemon.yaml" <<EOF
listen: 127.0.0.1:0
projects:
  - name: default
    repo_path: $work/project
    trunk: main
    adapter: sqlite
    db_path: $HOME/.hboard/default/board.db
EOF
        cd "$work/project"
        "$bin" up --foreground >"$work/up.out" 2>"$work/up.err" &
        pid=$!
        addr=""
        for _i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
            if [[ -f "$HOME/.hboard/daemon.addr" ]]; then
                addr=$(tr -d '[:space:]' < "$HOME/.hboard/daemon.addr")
                if [[ -n "$addr" ]]; then
                    break
                fi
            fi
            if ! kill -0 "$pid" 2>/dev/null; then
                echo "release: daemon exited before listening" >&2
                cat "$work/up.err" >&2 || true
                exit 1
            fi
            sleep 1
        done
        if [[ -z "$addr" ]]; then
            echo "release: daemon.addr was not written" >&2
            cat "$work/up.err" >&2 || true
            exit 1
        fi
        json=$("$bin" status --json --url "$addr") || {
            echo "release: status failed" >&2
            cat "$work/up.err" >&2 || true
            exit 1
        }
        source_name=$(printf '%s\n' "$json" | app_source_from_json) || die "release: status JSON has no app.source"
        require_dist_source "$source_name"
    )
}
