#!/usr/bin/env bash
set -eu
set -o pipefail

readonly HBOARD_RELEASE_REPO="Herklos/Board"

die() { printf 'install: %s\n' "$*" >&2; exit 1; }

usage() {
    cat <<'HELP'
Usage: install.sh [install|update|rollback|uninstall] [options]
  --version VERSION          Download a specific release
  --prefix DIR               Installation prefix (default: ~/.local)
  --service --project-dir P  Install and enable a user service
  --verify-attestation       Verify the archive with gh
  --force                    Reinstall or permit a downgrade
  --no-backup                Skip the pre-update backup
  --dry-run                  Describe the operation without installing or deleting
  --purge                    Delete local data during uninstall after confirmation
  --yes                      Confirm purge without a terminal
  --keep-backups             Keep ~/.hboard/backups during purge
  --help                     Show this help
HELP
}

release_url() {
    case "$1" in
        https://*) return 0 ;;
        http://*)
            [[ ${1#http://} =~ ^(127\.0\.0\.1|localhost|\[::1\])(:[0-9]+)?(/|$) ]]
            ;;
        *) return 1 ;;
    esac
}

download() {
    local url="$1" output="$2" protocol status
    local network_args=()
    # Follow redirects individually so every hop passes the same host policy.
    local redirects=0
    while [[ "$redirects" -le 10 ]]; do
        release_url "$url" || die "HTTPS is required outside loopback: $url"
        protocol='=https'
        network_args=()
        case "$url" in
            http://*) protocol='=http'; network_args=(--noproxy '*') ;;
        esac
        status=$(curl -q "${network_args[@]+"${network_args[@]}"}" --silent --show-error --proto "$protocol" --max-time 300 \
            -o "$output" -w '%{http_code} %{redirect_url}' -- "$url") ||
            die "cannot download the release from $url"
        case "$status" in
            200\ *) return ;;
            301\ *|302\ *|303\ *|307\ *|308\ *)
                url=${status#* }
                redirects=$((redirects + 1))
                ;;
            *)
                die "release unavailable (HTTP ${status%% *}). Download and unpack the archive manually, then run its install.sh --project-dir P <unpacked-directory>."
                ;;
        esac
    done
    die "too many release redirects"
}

checksum() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum < "$1"
    else
        shasum -a 256 < "$1"
    fi
}

verify_file() {
    local digest
    [[ "$2" =~ ^[[:xdigit:]]{64}$ ]] || die "invalid checksum for $1"
    [[ -f "$1" && ! -L "$1" ]] || die "missing regular file: $1"
    digest=$(checksum "$1")
    [[ "${digest%% *}" == "$2" ]] || die "checksum mismatch for $1"
}

version_of() {
    local identity
    identity=$("$1" --version) || die "cannot read version from $1"
    [[ "$identity" == "$2 "* ]] || die "unexpected version output from $1"
    printf '%s\n' "${identity#* }"
}

valid_version() {
    [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$ ]]
}

older_than() {
    LC_ALL=C awk -v next_version="$1" -v current_version="$2" '
        BEGIN {
            sub(/\+.*/, "", next_version)
            sub(/\+.*/, "", current_version)
            split(next_version, a, "-")
            split(current_version, b, "-")
            split(a[1], x, ".")
            split(b[1], y, ".")
            for (i = 1; i <= 3; i++)
                if (x[i]+0 != y[i]+0) exit !(x[i]+0 < y[i]+0)
            a_pre = substr(next_version, length(a[1])+2)
            b_pre = substr(current_version, length(b[1])+2)
            if (a_pre == "" || b_pre == "") exit !(a_pre != "" && b_pre == "")
            na = split(a_pre, x, ".")
            nb = split(b_pre, y, ".")
            for (i = 1; i <= na && i <= nb; i++) {
                if ("." x[i] == "." y[i]) continue
                xn = x[i] ~ /^[0-9]+$/
                yn = y[i] ~ /^[0-9]+$/
                if (xn && yn) exit !(x[i]+0 < y[i]+0)
                if (xn != yn) exit !xn
                exit !("." x[i] < "." y[i])
            }
            exit !(na < nb)
        }'
}

fetch_release() {
    local base="${HBOARD_RELEASE_BASE:-https://github.com/$HBOARD_RELEASE_REPO}"
    local directory suffix archive digest name count=0 root entry archive_digest
    base=${base%/}
    release_url "$base" || die 'HBOARD_RELEASE_BASE must use HTTPS outside loopback'
    directory="$base/releases/latest/download"
    if [[ -n "$requested_version" ]]; then
        directory="$base/releases/download/v$requested_version"
    fi
    download "$directory/SHA256SUMS" "$temp/outer"
    suffix="-$os-$arch.tar.gz"
    while read -r digest name; do
        name=${name#\*}
        case "$name" in
            hboard-*"$suffix")
                entry=${name#hboard-}
                entry=${entry%"$suffix"}
                valid_version "$entry" || continue
                [[ -z "$requested_version" || "$entry" == "$requested_version" ]] || continue
                version=$entry
                archive=$name
                archive_digest=$digest
                count=$((count + 1))
                ;;
        esac
    done < "$temp/outer"
    [[ "$count" -eq 1 ]] || die "expected one release asset for $os/$arch"
    download "$directory/$archive" "$temp/$archive"
    verify_file "$temp/$archive" "$archive_digest"
    if [[ "$attestation" -eq 1 ]]; then
        GH_PROMPT_DISABLED=1 gh attestation verify "$temp/$archive" --repo "$HBOARD_RELEASE_REPO" ||
            die 'release attestation verification failed'
    fi
    root=${archive%.tar.gz}
    tar -tzf "$temp/$archive" > "$temp/entries" || die 'cannot read archive'
    while IFS= read -r entry; do
        case "$entry" in
            *'/../'*|*'/..'|*'//'*|*$'\r'*) die "unsafe archive path: $entry" ;;
            "$root"|"$root/"*) ;;
            *) die "unexpected archive path: $entry" ;;
        esac
    done < "$temp/entries"
    tar -tvzf "$temp/$archive" > "$temp/types"
    if LC_ALL=C awk 'substr($0,1,1) != "-" && substr($0,1,1) != "d" { bad=1 } END { exit !bad }' "$temp/types"; then
        die 'archive contains links or special files'
    fi
    tar -xzf "$temp/$archive" -C "$temp"
    release="$temp/$root"
    [[ -s "$release/SHA256SUMS" ]] || die 'missing internal SHA256SUMS'
    while read -r digest name; do
        name=${name#\*}
        name=${name#./}
        case "/$name/" in *'/../'*|*'//'*) die "unsafe checksum path: $name" ;; esac
        verify_file "$release/$name" "$digest"
        printf '%s\n' "$name"
    done < "$release/SHA256SUMS" > "$temp/verified"
    (cd "$release" && find . -type f ! -path './SHA256SUMS' -print | sed 's|^./||' | LC_ALL=C sort) > "$temp/files"
    LC_ALL=C sort "$temp/verified" > "$temp/sorted"
    cmp -s "$temp/files" "$temp/sorted" || die 'internal SHA256SUMS does not match archive files'
    verify_pair "$release/bin" '' "$version"
}

verify_pair() {
    local board runner
    board=$(version_of "$1/hboard$2" hboard)
    runner=$(version_of "$1/hboard-runner$2" hboard-runner)
    [[ "$board" == "$runner" && "${board%% *}" == "$3" ]] ||
        die 'hboard and hboard-runner build identities do not match the release'
}

service_active() {
    [[ -f "$unit" ]] || return 1
    case "$os" in
        darwin) launchctl print "$service_target" >/dev/null 2>&1 ;;
        linux) systemctl --user is-active --quiet hboard.service ;;
    esac
}

stop_service() {
    case "$os" in
        darwin) launchctl bootout "$service_target" ;;
        linux) systemctl --user stop hboard.service ;;
    esac
}

start_service() {
    case "$os" in
        darwin) launchctl bootstrap "$service_domain" "$unit" ;;
        linux) systemctl --user start hboard.service ;;
    esac
}

enable_service() {
    case "$os" in
        darwin) start_service ;;
        linux)
            systemctl --user daemon-reload
            systemctl --user enable --now hboard.service
            ;;
    esac
}

remove_service() {
    [[ -f "$unit" ]] || return 0
    case "$os" in
        darwin) if service_active; then stop_service; fi ;;
        linux) systemctl --user disable --now hboard.service ;;
    esac
}

daemon_answers() {
    local address
    [[ -f "$daemon_home/daemon.addr" ]] || return 1
    address=$(cat "$daemon_home/daemon.addr")
    address=${address#http://}
    [[ "$address" =~ ^(127\.0\.0\.1|localhost|\[::1\]):([0-9]{1,5})$ ]] || return 1
    # Use a numeric address, no proxy and no redirects.
    address=${address/#localhost:/127.0.0.1:}
    curl -q --silent --noproxy '*' --proto '=http' --max-time 2 \
        --output /dev/null -- "http://$address/"
}

read_manifest() {
    local key value
    [[ -f "$manifest" ]] || return 0
    while IFS='=' read -r key value; do
        case "$key" in
            prefix)
                [[ "$value" == /* && "$value" != / ]] || die 'invalid manifest prefix'
                if [[ "$prefix_set" -eq 0 ]]; then prefix=$value; fi
                ;;
            unit)
                [[ "$value" == "$unit" ]] || die "unexpected service unit in manifest: $value"
                ;;
        esac
    done < "$manifest"
}

snapshot_bins() {
    local file
    mkdir -p "$bin"
    stage=$(mktemp -d "$bin/.hboard-install.XXXXXX")
    for file in hboard hboard-runner hboard.prev hboard-runner.prev; do
        [[ ! -L "$bin/$file" && ! -d "$bin/$file" ]] || die "unsafe binary destination: $bin/$file"
        if [[ -f "$bin/$file" ]]; then cp -p "$bin/$file" "$stage/$file"; fi
    done
}

cleanup() {
    local status=$? file
    if [[ "$changing" -eq 1 ]]; then
        if [[ "$service_started" -eq 1 ]]; then stop_service || true; fi
        for file in hboard hboard-runner hboard.prev hboard-runner.prev; do
            if [[ -f "$stage/$file" ]]; then
                mv -f "$stage/$file" "$bin/$file" || printf 'Restore %s from %s\n' "$file" "$stage" >&2
            else
                rm -f "$bin/$file" || true
            fi
        done
        if [[ "$service_changed" -eq 1 ]]; then
            if [[ -f "$temp/unit" ]]; then
                cp -p "$temp/unit" "$unit" || true
            else
                rm -f "$unit" || true
            fi
        fi
        if [[ "$restart" -eq 1 ]]; then start_service || true; fi
        printf 'Installation did not complete.\n' >&2
    fi
    if [[ -n "$manifest_stage" ]]; then rm -f "$manifest_stage"; fi
    if [[ -n "$stage" && "$changing" -eq 0 ]]; then rm -rf "$stage"; fi
    if [[ -n "$temp" ]]; then rm -rf "$temp"; fi
    exit "$status"
}

prepare_service() (
    [[ ! -d "$unit" ]] || die "service destination is a directory: $unit"
    # Use the verified archive's renderer and templates, including for older releases.
    source "$release/packaging-common.sh"
    local template
    case "$os" in
        darwin) template="$release/packaging/dev.hboard.daemon.plist" ;;
        linux) template="$release/packaging/hboard.service" ;;
    esac
    project=$(abs_existing_dir "$project")
    if is_daemon_home_dir "$project"; then
        die "install: refusing --project-dir $project (it is the daemon home)"
    fi
    render_unit "$template" "$temp/new-unit" "$prefix" "$project" "$HOME"
)

install_unit() {
    if [[ -f "$unit" ]]; then
        if [[ "$force" -eq 0 ]]; then
            printf 'unit already installed, left unchanged: %s\n' "$unit"
            return
        fi
        local backup="$unit.bak"
        if [[ -e "$backup" ]]; then backup="$backup.$(date +%Y%m%d%H%M%S)"; fi
        cp "$unit" "$backup"
    fi
    mkdir -p "$(dirname "$unit")"
    install -m 644 "$temp/new-unit" "$unit"
}

swap_bins() {
    local file enable=0
    snapshot_bins
    for file in hboard hboard-runner; do
        if [[ "$command" == rollback ]]; then
            cp -p "$stage/$file.prev" "$stage/new-$file"
        else
            install -m 755 "$release/bin/$file" "$stage/new-$file"
        fi
        if [[ "$os" == darwin ]] && command -v xattr >/dev/null 2>&1; then
            xattr -d com.apple.quarantine "$stage/new-$file" 2>/dev/null || true
        fi
        if [[ -f "$stage/hboard" && -f "$stage/hboard-runner" ]]; then
            cp -p "$stage/$file" "$stage/prev-$file"
        fi
    done
    mkdir -p "$(dirname "$manifest")"
    manifest_stage=$(mktemp "$manifest.XXXXXX")
    {
        printf 'prefix=%s\nfile=%s\nfile=%s\nversion=%s\n' "$prefix" "$bin/hboard" "$bin/hboard-runner" "$version"
        if [[ "$with_service" -eq 1 || -f "$unit" ]]; then printf 'unit=%s\n' "$unit"; fi
    } > "$manifest_stage"
    if [[ "$with_service" -eq 1 && -f "$unit" ]]; then cp -p "$unit" "$temp/unit"; fi
    if service_active; then
        stop_service
        restart=1
    fi
    changing=1
    for file in hboard hboard-runner; do
        if [[ -f "$stage/prev-$file" ]]; then mv -f "$stage/prev-$file" "$bin/$file.prev"; fi
        mv -f "$stage/new-$file" "$bin/$file"
    done
    if [[ "$with_service" -eq 1 ]]; then
        service_changed=1
        install_unit
        enable=1
    fi
    if [[ "$restart" -eq 1 ]]; then
        if [[ "$enable" -eq 1 && "$os" == linux ]]; then systemctl --user daemon-reload; fi
        service_started=1
        start_service
    elif daemon_answers; then
        printf 'Restart the daemon with %s restart.\n' "$bin/hboard"
    elif [[ "$enable" -eq 1 ]]; then
        service_started=1
        enable_service
    fi
    mv -f "$manifest_stage" "$manifest"
    changing=0
    printf '%s %s\n' "$command" "$version"
    case ":$PATH:" in *":$bin:"*) ;; *) printf 'Add %s to PATH.\n' "$bin" >&2 ;; esac
}

plan_path() {
    local size
    size=$(du -sk "$1") || die "cannot size $1"
    printf '  %s KiB  %s\n' "${size%%[[:space:]]*}" "$1"
}

purge_guard() {
    [[ ! -L "$daemon_home" ]] || die 'refusing purge of a symbolic link'
    # A fresh install that never ran hboard init or up has no data to purge.
    [[ -e "$daemon_home" ]] || return 0
    [[ -f "$daemon_home/daemon.yaml" || -f "$daemon_home/tokens.db" ]] ||
        die 'purge requires daemon.yaml or tokens.db in ~/.hboard'
}

config_paths() {
    # Board writes block YAML with scalar repo_path values. Keep their spaces.
    awk '
        /^[[:space:]]*(-[[:space:]]*)?repo_path:[[:space:]]*/ {
            sub(/^[[:space:]]*(-[[:space:]]*)?repo_path:[[:space:]]*/, "")
            sub(/[[:space:]]+#.*$/, "")
            sub(/[[:space:]]+$/, "")
            if ($0 ~ /^".*"$/ || $0 ~ /^\047.*\047$/) $0=substr($0,2,length($0)-2)
            if (length) print
        }
    ' "$1"
}

confirm_purge() {
    local path answer tty="${HBOARD_INSTALL_TTY-/dev/tty}"
    purge_guard
    printf 'SERA SUPPRIMÉ\n'
    for path in "${remove_paths[@]}"; do plan_path "$path"; done
    printf 'JAMAIS TOUCHÉ\n'
    if [[ -f "$daemon_home/daemon.yaml" ]]; then
        local repo_paths
        repo_paths=$(config_paths "$daemon_home/daemon.yaml")
        while IFS= read -r path; do
            [[ -n "$path" ]] || continue
            if [[ "$path" != /* ]]; then path="$PWD/$path"; fi
            printf '  %s/.hboard/\n  %s/.hboard/harness/\n' "${path%/}" "${path%/}"
            local project_data
            for project_data in "$path" "$path/.hboard" "$path/.hboard/harness"; do
                if [[ -d "$project_data" ]]; then project_data=$(cd "$project_data" && pwd -P); fi
                case "$project_data/" in "$daemon_home/"*)
                    die "cannot preserve project data inside the daemon home: $project_data" ;;
                esac
            done
        done <<< "$repo_paths"
        awk '/^backup:/ { show=1 } show && !/^backup:/ && /^[^[:space:]#]/ { exit } show { print "  " $0 }' \
            "$daemon_home/daemon.yaml"
    fi
    if [[ "$keep_backups" -eq 1 && -d "$daemon_home/backups" ]]; then
        printf '  %s\n' "$daemon_home/backups"
    fi
    if [[ -e "$HOME/.cargo/bin/hboard" ]]; then printf '  %s\n' "$HOME/.cargo/bin/hboard"; fi
    if [[ -f "$codex_home/hooks.json" ]]; then
        if grep -in hboard "$codex_home/hooks.json"; then
            printf '  Pour retirer les hooks hboard, éditez %s et retirez uniquement les entrées hboard.\n' \
                "$codex_home/hooks.json"
        fi
    fi
    if [[ "$dry_run" -eq 1 || "$yes" -eq 1 ]]; then return; fi
    [[ -n "$tty" ]] || die 'purge without a terminal requires --purge --yes'
    printf 'Saisissez exactement « purge » pour confirmer.\n' >&2
    if ! { IFS= read -r answer < "$tty"; } 2>/dev/null; then
        die 'purge without a terminal requires --purge --yes'
    fi
    [[ "$answer" == purge ]] || die 'purge cancelled'
}

uninstall() {
    local path
    local remove_paths=()
    for path in "$unit" "$unit".bak* "$bin/hboard" "$bin/hboard-runner" \
        "$bin/hboard.prev" "$bin/hboard-runner.prev" "$manifest"; do
        if [[ -e "$path" || -L "$path" ]]; then
            [[ ! -d "$path" || -L "$path" ]] || die "expected a file: $path"
            remove_paths+=("$path")
        fi
    done
    if [[ "$purge" -eq 1 ]]; then
        purge_guard
        for path in "$codex_home"/hboard-*.config.toml; do
            if [[ -f "$path" || -L "$path" ]]; then remove_paths+=("$path"); fi
        done
        if [[ "$keep_backups" -eq 1 ]]; then
            for path in "$daemon_home"/* "$daemon_home"/.[!.]* "$daemon_home"/..?*; do
                [[ "$path" != "$daemon_home/backups" ]] || continue
                if [[ -e "$path" || -L "$path" ]]; then remove_paths+=("$path"); fi
            done
        elif [[ -e "$daemon_home" ]]; then
            remove_paths+=("$daemon_home")
        else
            printf 'No %s to purge.\n' "$daemon_home" >&2
        fi
        confirm_purge
    elif [[ "$dry_run" -eq 1 ]]; then
        for path in "${remove_paths[@]+${remove_paths[@]}}"; do plan_path "$path"; done
    fi
    if [[ "$dry_run" -eq 1 ]]; then return; fi
    remove_service
    if daemon_answers; then
        die "the daemon still answers. Stop it with $bin/hboard stop and retry."
    fi
    if [[ "$purge" -eq 1 ]]; then
        purge_guard
        rm -rf "${remove_paths[@]+${remove_paths[@]}}"
    else
        rm -f "${remove_paths[@]+${remove_paths[@]}}"
    fi
    # The manifest directory belongs to hboard. Remove it only when empty.
    rmdir "$(dirname "$manifest")" 2>/dev/null || true
}

install_or_update() {
    local identity current='' backup_dir
    if [[ "$attestation" -eq 1 ]]; then
        command -v gh >/dev/null 2>&1 || die '--verify-attestation requires gh'
    fi
    fetch_release
    if [[ -x "$bin/hboard" ]]; then
        identity=$(version_of "$bin/hboard" hboard)
        current=${identity%% *}
        valid_version "$current" || die "invalid installed version: $current"
        verify_pair "$bin" '' "$current"
        if [[ "$force" -eq 0 ]]; then
            if [[ "$version" == "$current" && ( "$with_service" -eq 0 || -f "$unit" ) ]]; then
                printf 'Already installed: %s\n' "$version"
                return
            fi
            if [[ -z "$requested_version" ]] && older_than "$version" "$current"; then
                die "downgrade from $current to $version requires --version or --force"
            fi
        fi
    fi
    if [[ "$dry_run" -eq 1 ]]; then
        printf 'Would %s %s in %s\n' "$command" "$version" "$bin"
        return
    fi
    if [[ "$with_service" -eq 1 ]]; then prepare_service; fi
    if [[ -n "$current" && "$no_backup" -eq 0 && -f "$daemon_home/daemon.yaml" ]]; then
        backup_dir="$daemon_home/backups/$(date -u +%Y%m%dT%H%M%SZ)"
        [[ ! -e "$backup_dir" ]] || die "backup destination already exists: $backup_dir"
        [[ ! -L "$daemon_home" && ! -L "$daemon_home/backups" ]] || die 'unsafe backup directory'
        mkdir -p "$daemon_home/backups"
        "$bin/hboard" backup --all --out "$backup_dir" || die 'backup failed. Retry with --no-backup to skip it.'
    fi
    swap_bins
}

main() {
    local command=install command_set=0 requested_version='' prefix_set=0 project=''
    local os arch prefix bin daemon_home unit manifest codex_home service_domain service_target
    local purge=0 yes=0 keep_backups=0 dry_run=0 force=0 no_backup=0 attestation=0 with_service=0
    local temp='' stage='' manifest_stage='' changing=0 restart=0 service_changed=0 service_started=0
    local version='' release='' identity
    while [[ $# -gt 0 ]]; do
        case "$1" in
            install|update|rollback|uninstall)
                [[ "$command_set" -eq 0 ]] || die 'specify one command'
                command=$1
                command_set=1
                ;;
            --version|--prefix|--project-dir)
                [[ $# -ge 2 && -n "$2" && "$2" != --* ]] || die "$1 needs a value"
                case "$1" in
                    --version) requested_version=${2#v}; valid_version "$requested_version" || die 'invalid version' ;;
                    --prefix) prefix=$2; prefix_set=1 ;;
                    --project-dir) project=$2 ;;
                esac
                shift
                ;;
            --purge) purge=1 ;;
            --yes) yes=1 ;;
            --keep-backups) keep_backups=1 ;;
            --dry-run) dry_run=1 ;;
            --force) force=1 ;;
            --no-backup) no_backup=1 ;;
            --verify-attestation) attestation=1 ;;
            --service) with_service=1 ;;
            --help|-h) usage; return ;;
            *) die "unknown argument: $1" ;;
        esac
        shift
    done
    [[ "$EUID" -ne 0 ]] || die 'user-level installation requires a non-root account'
    [[ "${HOME:-}" == /* && -d "$HOME" ]] || die 'HOME must be an existing absolute directory'
    HOME=$(cd "$HOME" && pwd -P)
    [[ "$HOME" != / ]] || die 'refusing HOME=/'
    [[ "$purge" -eq 0 || "$command" == uninstall ]] || die '--purge requires uninstall'
    [[ "$keep_backups" -eq 0 || "$purge" -eq 1 ]] || die '--keep-backups requires --purge'
    if [[ "$with_service" -eq 1 ]]; then
        [[ "$command" == install || "$command" == update ]] || die '--service requires install or update'
        [[ -n "$project" && -d "$project" ]] || die '--service requires an existing --project-dir'
    elif [[ -n "$project" ]]; then
        die '--project-dir requires --service'
    fi
    os=${HBOARD_INSTALL_OS:-$(uname -s)}
    os=$(printf '%s' "$os" | tr '[:upper:]' '[:lower:]')
    arch=${HBOARD_INSTALL_ARCH:-$(uname -m)}
    [[ "$arch" =~ ^[a-zA-Z0-9_]+$ ]] || die "unsupported architecture: $arch"
    daemon_home="$HOME/.hboard"
    manifest="${XDG_DATA_HOME:-$HOME/.local/share}/hboard/install.manifest"
    codex_home="${CODEX_HOME:-$HOME/.codex}"
    case "$os" in
        darwin)
            unit="$HOME/Library/LaunchAgents/dev.hboard.daemon.plist"
            service_domain="gui/$EUID"
            service_target="$service_domain/dev.hboard.daemon"
            ;;
        linux) unit="$HOME/.config/systemd/user/hboard.service" ;;
        *) die "unsupported OS: $os" ;;
    esac
    read_manifest
    prefix=${prefix:-$HOME/.local}
    case "$prefix" in
        '~') prefix=$HOME ;;
        '~/'*) prefix="$HOME/${prefix:2}" ;;
        /*) ;;
        *) prefix="$PWD/$prefix" ;;
    esac
    prefix=${prefix%/}
    [[ -n "$prefix" && "$prefix" != *$'\n'* ]] || die 'unsafe prefix'
    bin="$prefix/bin"
    if [[ -d "$bin" ]]; then bin=$(cd "$bin" && pwd -P); fi
    if [[ -d "$HOME/.cargo/bin" && "$bin" == "$(cd "$HOME/.cargo/bin" && pwd -P)" ]]; then
        die 'refusing to modify Cargo-installed binaries'
    fi
    case "$bin/" in "$daemon_home/"*) die 'the binary directory cannot be in the daemon home' ;; esac
    if [[ "$command" == uninstall ]]; then
        uninstall
        return
    fi
    # Keep main's local state alive when the transaction's EXIT trap runs.
    (
        trap cleanup EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        temp=$(mktemp -d "${TMPDIR:-/tmp}/hboard-release.XXXXXX")
        if [[ "$command" == rollback ]]; then
            identity=$(version_of "$bin/hboard.prev" hboard)
            version=${identity%% *}
            valid_version "$version" || die 'invalid rollback version'
            verify_pair "$bin" .prev "$version"
            if [[ "$dry_run" -eq 1 ]]; then
                printf 'Would roll back to %s in %s\n' "$version" "$bin"
                exit 0
            fi
            swap_bins
            printf 'Migrated databases may require restoring a backup.\n'
        else
            install_or_update
        fi
        exit 0
    )
}

main "$@"
