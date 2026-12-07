#!/usr/bin/env bash
set -euo pipefail

fail() { echo "ci-smoke: $*" >&2; exit 1; }
[[ $# == 1 ]] || fail 'usage: ci-smoke.sh BIN_DIR'
bin=$(cd "$1" && pwd -P)
root=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/packaging-common.sh
source "$root/scripts/packaging-common.sh"

sandbox=$(mktemp -d /tmp/hboard-ci-smoke.XXXXXX)
pid=''
cleanup() {
    if [[ -n "$pid" ]]; then
        kill -KILL "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    rm -rf "$sandbox"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export HOME="$sandbox/home"
mkdir "$HOME" "$sandbox/project"
[[ -d "$HOME" && ! -L "$HOME" && "$(cd "$HOME" && pwd -P)" == "$(cd "$sandbox" && pwd -P)/home" ]] ||
    fail 'HOME must be the temporary directory created for this run'
export HBOARD_URL=http://127.0.0.1:0
export NO_PROXY=127.0.0.1 no_proxy=127.0.0.1

cd "$sandbox/project"
verify_binary_pair "$bin/hboard" "$bin/hboard-runner"
"$bin/hboard" init

# Let the daemon itself bind an ephemeral port.
config="$HOME/.hboard/daemon.yaml"
sed 's/^listen:.*/listen: 127.0.0.1:0/' "$config" > "$sandbox/daemon.yaml"
[[ $(grep -c '^listen: 127\.0\.0\.1:0$' "$sandbox/daemon.yaml") == 1 ]] ||
    fail 'could not set an ephemeral loopback listener'
mv "$sandbox/daemon.yaml" "$config"
"$bin/hboard" validate

"$bin/hboard" daemon > "$sandbox/daemon.log" 2>&1 &
pid=$!
addr=''
for ((attempt=0; attempt<100; attempt++)); do
    addr=$(awk '/^listening on / { print $3; exit }' "$sandbox/daemon.log")
    [[ -z "$addr" ]] || break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.1
done
[[ "$addr" =~ ^127\.0\.0\.1:([1-9][0-9]+)$ && "$addr" != 127.0.0.1:7878 ]] ||
    fail 'daemon did not announce an ephemeral loopback listener'
export HBOARD_URL="http://$addr"
"$bin/hboard" status --json >/dev/null

kill -TERM "$pid"
for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.1
done
kill -0 "$pid" 2>/dev/null && fail "daemon $pid did not stop"
daemon_pid=$pid
pid=''
wait "$daemon_pid" || fail 'daemon shutdown failed'

curl_status=0
curl --noproxy '*' --connect-timeout 2 --max-time 3 --silent --output /dev/null "$HBOARD_URL/" || curl_status=$?
[[ "$curl_status" == 7 ]] || fail "port still reachable or probe failed at $addr (curl exit $curl_status)"
echo "ci-smoke: status OK, daemon $daemon_pid stopped, port ${addr##*:} closed"
