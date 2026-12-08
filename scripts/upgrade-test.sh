#!/usr/bin/env bash
# Real upgrade: official v0.1.0 data, then the candidate binary on that database.
# Usage:
#   HBOARD_BIN=/path/to/candidate [V010_BIN=/path/to/hboard-0.1.0] \
#     [HEAVY_LOCK=/tmp/michel-r14-heavy.lock] bash scripts/upgrade-test.sh
# The last line is "UPGRADE OK" only when every check passed.
set -euo pipefail

PATH="/usr/bin:/bin:/usr/sbin:/sbin:${PATH:-}"

fail() {
    echo "upgrade-test: $*" >&2
    if [[ -n "${daemon_log:-}" && -f "${daemon_log}" ]]; then
        echo "--- daemon log (tail) ---" >&2
        tail -n 40 "$daemon_log" >&2 || true
    fi
    exit 1
}

step() {
    step_name=$1
    step_started=$SECONDS
    echo "STEP $step_name"
}

step_done() {
    local elapsed=$((SECONDS - step_started))
    echo "STEP ${step_name} done in ${elapsed}s"
    echo "${step_name} ${elapsed}" >>"$sandbox/durations.txt"
}

# Official darwin-arm64 v0.1.0 binary (not the archive). Other platforms take
# the archive digest from the release SHA256SUMS and hash the extracted binary.
DARWIN_ARM64_BIN_SHA=b709f209e207c0201eea22e3dbefef55524b19b13bbe8fa03e851ef71a332477
RELEASE_TAG=v0.1.0
RELEASE_BASE="https://github.com/Herklos/Board/releases/download/${RELEASE_TAG}"

root=$(cd "$(dirname "$0")/.." && pwd)
real_home=$HOME
real_xdg=${XDG_CACHE_HOME:-}
cache=${real_xdg:-$real_home/.cache}/hboard-upgrade-test

[[ -n "${HBOARD_BIN:-}" && -x "$HBOARD_BIN" ]] || fail "HBOARD_BIN must be an executable candidate"
HBOARD_BIN=$(cd "$(dirname "$HBOARD_BIN")" && pwd)/$(basename "$HBOARD_BIN")

platform_asset() {
    case "$(uname -s)-$(uname -m)" in
        Darwin-arm64) echo hboard-0.1.0-darwin-arm64.tar.gz ;;
        Linux-x86_64) echo hboard-0.1.0-linux-x86_64.tar.gz ;;
        *) fail "unsupported platform $(uname -s)-$(uname -m); this check covers darwin-arm64 and linux-x86_64" ;;
    esac
}

sha256_file() {
    shasum -a 256 "$1" | awk '{print $1}'
}

fetch_sums() {
    mkdir -p "$cache"
    curl --fail --silent --show-error --location --max-time 60 \
        -o "$cache/SHA256SUMS" "$RELEASE_BASE/SHA256SUMS" \
        || fail "could not download SHA256SUMS"
}

archive_sha_from_sums() {
    local asset=$1 line
    line=$(awk -v name="$asset" '$2 == name { print $1 }' "$cache/SHA256SUMS")
    [[ -n "$line" ]] || fail "SHA256SUMS has no entry for $asset"
    echo "$line"
}

download_official_binary() {
    local asset extracted
    asset=$(platform_asset)
    fetch_sums
    if [[ ! -f "$cache/$asset" ]] || [[ "$(sha256_file "$cache/$asset")" != "$(archive_sha_from_sums "$asset")" ]]; then
        curl --fail --silent --show-error --location --max-time 180 \
            -o "$cache/$asset.partial" "$RELEASE_BASE/$asset" \
            || fail "could not download $asset"
        mv "$cache/$asset.partial" "$cache/$asset"
    fi
    [[ "$(sha256_file "$cache/$asset")" == "$(archive_sha_from_sums "$asset")" ]] \
        || fail "archive sha256 does not match SHA256SUMS for $asset"
    rm -rf "$cache/unpack"
    mkdir -p "$cache/unpack"
    tar -xzf "$cache/$asset" -C "$cache/unpack"
    extracted=$(python3 -c 'import os,sys
for dirpath, _dirs, files in os.walk(sys.argv[1]):
    if dirpath.endswith("/bin") and "hboard" in files:
        print(os.path.join(dirpath, "hboard"))
        break
' "$cache/unpack")
    [[ -n "$extracted" && -x "$extracted" ]] || fail "archive has no bin/hboard"
    if [[ "$(uname -s)-$(uname -m)" == Darwin-arm64 ]]; then
        [[ "$(sha256_file "$extracted")" == "$DARWIN_ARM64_BIN_SHA" ]] \
            || fail "extracted darwin-arm64 binary does not match the pinned official sha256"
    fi
    echo "$extracted"
}

verify_v010() {
    local got asset official extracted
    if [[ -n "${V010_BIN:-}" ]]; then
        [[ -x "$V010_BIN" ]] || fail "V010_BIN is not executable"
        V010_BIN=$(cd "$(dirname "$V010_BIN")" && pwd)/$(basename "$V010_BIN")
        got=$(sha256_file "$V010_BIN")
        if [[ "$(uname -s)-$(uname -m)" == Darwin-arm64 ]]; then
            [[ "$got" == "$DARWIN_ARM64_BIN_SHA" ]] \
                || fail "V010_BIN sha256 ${got} does not match official darwin-arm64 ${DARWIN_ARM64_BIN_SHA}"
        else
            asset=$(platform_asset)
            fetch_sums
            official=$(archive_sha_from_sums "$asset")
            extracted=$(download_official_binary)
            [[ "$(sha256_file "$V010_BIN")" == "$(sha256_file "$extracted")" ]] \
                || fail "V010_BIN sha256 does not match the official binary inside ${asset} (archive sha256 ${official})"
        fi
    else
        V010_BIN=$(download_official_binary)
    fi
}

command -v curl >/dev/null || fail "curl is required"
command -v python3 >/dev/null || fail "python3 is required"
command -v sqlite3 >/dev/null || fail "sqlite3 is required"
command -v shasum >/dev/null || fail "shasum is required"

verify_v010

sandbox=$(mktemp -d "${TMPDIR:-/tmp}/hboard-upgrade.XXXXXX")
daemon_pid=''
lock_pid=''
daemon_log=''
PORT=''

cleanup() {
    local status=$?
    if [[ -n "${daemon_pid}" ]] && kill -0 "$daemon_pid" 2>/dev/null; then
        kill -TERM "$daemon_pid" 2>/dev/null || true
        wait "$daemon_pid" 2>/dev/null || true
    fi
    if [[ -n "${lock_pid}" ]] && kill -0 "$lock_pid" 2>/dev/null; then
        kill -TERM "$lock_pid" 2>/dev/null || true
        wait "$lock_pid" 2>/dev/null || true
    fi
    if [[ -n "${sandbox:-}" && -d "$sandbox" ]]; then
        rm -rf "$sandbox"
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

free_port() {
    python3 -c 'import socket,sys
s=socket.socket()
s.bind(("127.0.0.1",0))
p=s.getsockname()[1]
s.close()
if p==7878:
    sys.exit(1)
print(p)'
}

pick_port() {
    local try
    for try in 1 2 3 4 5 6 7 8; do
        if PORT=$(free_port); then
            export HBOARD_URL="http://127.0.0.1:${PORT}"
            return 0
        fi
    done
    fail "could not find a free loopback port other than 7878"
}

set_listen() {
    local home=$1
    python3 - "$home/.hboard/daemon.yaml" "$PORT" <<'PY'
import sys
path, port = sys.argv[1], sys.argv[2]
lines = open(path).read().splitlines()
out = []
seen = False
for line in lines:
    if line.startswith("listen:"):
        out.append("listen: 127.0.0.1:%s" % port)
        seen = True
    else:
        out.append(line)
if not seen:
    sys.exit("daemon.yaml has no listen line")
open(path, "w").write("\n".join(out) + "\n")
PY
}

wait_until_listening() {
    local i addr=''
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 \
        21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 \
        41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 \
        61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 \
        81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100; do
        addr=$(awk '/^listening on / { print $3; exit }' "$daemon_log" || true)
        if [[ -n "$addr" ]]; then
            break
        fi
        if ! kill -0 "$daemon_pid" 2>/dev/null; then
            fail "daemon exited before listening"
        fi
        sleep 0.1
    done
    [[ "$addr" == "127.0.0.1:${PORT}" ]] || fail "daemon listened on ${addr:-nothing}"
    [[ "$PORT" != 7878 ]] || fail "refusing port 7878"
    export HBOARD_URL="http://127.0.0.1:${PORT}"
}

start_daemon() {
    local bin=$1
    daemon_log=$2
    : >"$daemon_log"
    if [[ -n "${HEAVY_LOCK:-}" ]]; then
        command -v lockf >/dev/null || fail "lockf is required when HEAVY_LOCK is set"
        # setsid so the daemon survives after lockf's shell exits and drops the lock.
        lockf "$HEAVY_LOCK" bash -c '
            python3 -c "import os,sys; os.setsid(); os.execv(sys.argv[1], [sys.argv[1], \"daemon\"])" "$1" >"$2" 2>&1 &
            echo $! >"$3"
            for _i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 \
                21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 \
                41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 \
                61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 \
                81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100; do
                if awk "/^listening on / { found=1 } END { exit !found }" "$2"; then
                    exit 0
                fi
                if ! kill -0 "$(cat "$3")" 2>/dev/null; then
                    exit 1
                fi
                sleep 0.1
            done
            exit 1
        ' _ "$bin" "$daemon_log" "$sandbox/daemon.pid" \
            || fail "daemon did not start under HEAVY_LOCK"
        daemon_pid=$(cat "$sandbox/daemon.pid")
    else
        "$bin" daemon >"$daemon_log" 2>&1 &
        daemon_pid=$!
    fi
    wait_until_listening
}

stop_daemon() {
    [[ -n "${daemon_pid}" ]] || return 0
    if kill -0 "$daemon_pid" 2>/dev/null; then
        kill -TERM "$daemon_pid" 2>/dev/null || true
        local i
        for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 \
            21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 \
            41 42 43 44 45 46 47 48 49 50; do
            kill -0 "$daemon_pid" 2>/dev/null || break
            sleep 0.1
        done
        if kill -0 "$daemon_pid" 2>/dev/null; then
            kill -KILL "$daemon_pid" 2>/dev/null || true
        fi
    fi
    wait "$daemon_pid" 2>/dev/null || true
    daemon_pid=''
}

write_curl_config() {
    python3 - "$HOME/.hboard/ui-secret" "$sandbox/curl.cfg" <<'PY'
import sys
secret = open(sys.argv[1]).read().strip()
# curl config; the secret stays in this mode-600 file and is never printed.
open(sys.argv[2], "w").write('header = "Cookie: hboard_ui=%s"\n' % secret)
PY
    chmod 600 "$sandbox/curl.cfg"
}

api() {
    local method=$1 path=$2 body=${3:-}
    local out=$sandbox/api-body.json
    local code
    if [[ "$method" == GET ]]; then
        code=$(curl --noproxy '*' --silent --show-error --config "$sandbox/curl.cfg" \
            --output "$out" --write-out '%{http_code}' \
            --connect-timeout 3 --max-time 15 \
            "${HBOARD_URL}${path}")
    else
        code=$(curl --noproxy '*' --silent --show-error --config "$sandbox/curl.cfg" \
            --output "$out" --write-out '%{http_code}' \
            --connect-timeout 3 --max-time 15 \
            -H 'Content-Type: application/json' \
            -H "Idempotency-Key: upgrade-${RANDOM}-${RANDOM}" \
            -d "$body" \
            "${HBOARD_URL}${path}")
    fi
    printf '%s' "$code"
}

checkpoint_db() {
    local db=$1
    sqlite3 "$db" "PRAGMA wal_checkpoint(TRUNCATE);" >/dev/null
}

# Same row image the candidate migration is checked against.
assert_same_record_rows() {
    local db=$1 label=$2
    local now=$sandbox/rows-now.txt
    sqlite3 "$db" "SELECT id, kind, status, fields_json FROM records ORDER BY id;" >"$now"
    python3 - "$sandbox/pre-fields.txt" "$now" "$label" <<'PY'
import sys
pre_path, now_path, label = sys.argv[1:]

def rows(path):
    return [line.rstrip("\n").split("|", 3) for line in open(path) if line.strip()]

pre, now = rows(pre_path), rows(now_path)
if pre != now:
    sys.exit("%s: id|kind|status|fields_json differ (%d rows vs snapshot %d)" % (label, len(now), len(pre)))
print("%s rows match pre-migration snapshot: %d" % (label, len(pre)))
PY
}

export HOME="$sandbox/home"
mkdir -p "$HOME" "$sandbox/project" "$sandbox/logs"
cd "$sandbox/project"
export NO_PROXY=127.0.0.1
export no_proxy=127.0.0.1
: >"$sandbox/durations.txt"

echo "v0.1.0: $V010_BIN"
echo "candidate: $HBOARD_BIN"
"$V010_BIN" --version
"$HBOARD_BIN" --version

step "seed 0.1.0"
pick_port
"$V010_BIN" init
set_listen "$HOME"
start_daemon "$V010_BIN" "$sandbox/logs/v010-seed.log"
write_curl_config

post_or_note() {
    local name=$1 body=$2 path=$3
    local code
    code=$(api POST "$path" "$body")
    if [[ "$code" == 200 ]]; then
        cp "$sandbox/api-body.json" "$sandbox/ok-${name}.json"
        echo "0.1.0 accepted ${name}"
    else
        echo "0.1.0 refused ${name} HTTP ${code}: $(python3 -c 'import pathlib; print(pathlib.Path("'"$sandbox"'/api-body.json").read_text()[:300])')"
        printf '%s\n' "$name" >>"$sandbox/refused.txt"
    fi
}

array_body=$(python3 -c 'import json; print(json.dumps({"title":"Array tags","criterion":"keep the array","kind":"task","fields":{"tags":["  Alpha ","beta\tGamma","ALPHA"]}}))')
post_or_note task-array "$array_body" /v1/records
post_or_note task-empty '{"title":"Empty tags","criterion":"keep empty","kind":"task","fields":{"tags":[]}}' /v1/records
post_or_note task-note '{"title":"Ordinary field","criterion":"keep the note","kind":"task","fields":{"note":"ordinary"}}' /v1/records
post_or_note task-scalar '{"title":"Scalar tags","criterion":"scalar refused or kept","kind":"task","fields":{"tags":"Urgent"}}' /v1/records
post_or_note task-number '{"title":"Number tags","criterion":"number refused or kept","kind":"task","fields":{"tags":17}}' /v1/records
post_or_note task-object '{"title":"Object tags","criterion":"object refused or kept","kind":"task","fields":{"tags":{"label":"x"}}}' /v1/records
post_or_note document '{"kind":"decision","body":"Product decision for the upgrade fixture.","fields":{"summary":"ordinary-doc"}}' /v1/documents

code=$(api GET /v1/board)
[[ "$code" == 200 ]] || fail "0.1.0 GET /v1/board returned ${code}"
cp "$sandbox/api-body.json" "$sandbox/api-before.json"
python3 - "$sandbox/api-before.json" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1]))
records = doc.get("records") or []
tasks = [r for r in records if r.get("kind") == "task"]
docs = [r for r in records if r.get("kind") in ("vision","persona","design","experience","decision","goal","memory")]
print("0.1.0 API sees tasks=%d documents=%d records=%d" % (len(tasks), len(docs), len(records)))
states = sorted({r.get("status") for r in tasks})
print("0.1.0 API task statuses: %s" % ", ".join(states) if states else "0.1.0 API task statuses: none")
PY

stop_daemon
db="$HOME/.hboard/default/board.db"
[[ -f "$db" ]] || fail "missing $db"
checkpoint_db "$db"

python3 - "$db" "$sandbox" <<'PY'
import json, sqlite3, sys
db, sandbox = sys.argv[1], sys.argv[2]
con = sqlite3.connect(db)
con.row_factory = sqlite3.Row
refused = set()
try:
    refused = set(open(sandbox + "/refused.txt").read().split())
except FileNotFoundError:
    pass
base = con.execute("SELECT * FROM records WHERE kind='task' ORDER BY id LIMIT 1").fetchone()
if base is None:
    sys.exit("no task row to clone")
cols = base.keys()

def insert(new_id, title, fields, status):
    data = dict(base)
    data["id"] = new_id
    data["status"] = status
    data["kind"] = "task"
    data["fields_json"] = json.dumps({
        "title": title,
        "criterion": "inserted because 0.1.0 refused this tags shape",
        "tags": fields,
    }, separators=(",", ":"), ensure_ascii=False)
    con.execute(
        "INSERT INTO records (%s) VALUES (%s)" % (",".join(cols), ",".join("?" for _ in cols)),
        [data[c] for c in cols],
    )
    print("SQL insert %s because 0.1.0 refused that tags shape" % new_id)

if "task-scalar" in refused:
    insert("default#upgrade-scalar", "Scalar tags", "Urgent", "open")
if "task-number" in refused:
    insert("default#upgrade-number", "Number tags", 17, "open")
if "task-object" in refused:
    insert("default#upgrade-object", "Object tags", {"label": "x"}, "open")

rows = list(con.execute("SELECT id, fields_json FROM records WHERE kind='task' ORDER BY id"))
want = {"in_progress": None, "done": None}
for rid, fields in rows:
    try:
        title = json.loads(fields).get("title")
    except ValueError:
        title = None
    if title == "Empty tags":
        want["in_progress"] = rid
    if title == "Ordinary field":
        want["done"] = rid
for status, rid in want.items():
    if rid:
        con.execute("UPDATE records SET status=? WHERE id=?", (status, rid))
        print("SQL status %s -> %s (0.1.0 file API only creates tasks as open)" % (rid, status))
con.commit()
PY

pick_port
set_listen "$HOME"
start_daemon "$V010_BIN" "$sandbox/logs/v010-read.log"
write_curl_config
code=$(api GET /v1/board)
[[ "$code" == 200 ]] || fail "0.1.0 re-read GET /v1/board returned ${code}"
cp "$sandbox/api-body.json" "$sandbox/api-snapshot.json"
python3 - "$sandbox/api-snapshot.json" "$db" <<'PY'
import json, sqlite3, sys
doc = json.load(open(sys.argv[1]))
records = doc.get("records") or []
tasks = [r for r in records if r.get("kind") == "task"]
docs = [r for r in records if r.get("kind") in ("vision","persona","design","experience","decision","goal","memory")]
print("SNAPSHOT 0.1.0 API projects=1 tasks=%d documents=%d" % (len(tasks), len(docs)))
print("SNAPSHOT 0.1.0 task statuses: %s" % ", ".join(sorted(r.get("status") or "" for r in tasks)))
con = sqlite3.connect(sys.argv[2])
n = con.execute("SELECT COUNT(*) FROM records WHERE kind='task'").fetchone()[0]
print("SNAPSHOT sqlite tasks=%d (API list may hide rows the board view skips)" % n)
PY
stop_daemon
checkpoint_db "$db"

mkdir -p "$sandbox/pre-migration"
cp "$db" "$sandbox/pre-migration/board.db"
sqlite3 "$db" "SELECT id, kind, status, fields_json FROM records ORDER BY id;" >"$sandbox/pre-fields.txt"
pre_version=$(sqlite3 "$db" "SELECT COALESCE(MAX(version),0) FROM schema_migrations;")
echo "pre-migration schema ${pre_version}"
step_done

step "migrate with candidate"
pick_port
set_listen "$HOME"
start_daemon "$HBOARD_BIN" "$sandbox/logs/candidate.log"
if grep -E -i 'record tags|pre_migration_backup|schema version' "$sandbox/logs/candidate.log" >/dev/null; then
    echo "candidate journal migration lines:"
    grep -E -i 'record tags|pre_migration_backup|schema version' "$sandbox/logs/candidate.log" || true
else
    echo "candidate journal: no line naming record tags or pre_migration_backup"
fi
write_curl_config
code=$(api GET /v1/board)
[[ "$code" == 200 ]] || fail "candidate GET /v1/board returned ${code}"
cp "$sandbox/api-body.json" "$sandbox/board-after.json"
code=$(api GET /v1/tags)
[[ "$code" == 200 ]] || fail "candidate GET /v1/tags returned ${code}"
cp "$sandbox/api-body.json" "$sandbox/tags-after.json"
stop_daemon
checkpoint_db "$db"
assert_same_record_rows "$db" "candidate"

python3 - "$db" "$sandbox/pre-fields.txt" "$sandbox/tags-after.json" "$sandbox/board-after.json" <<'PY'
import json, sqlite3, sys
db, pre_path, tags_path, board_path = sys.argv[1:]
con = sqlite3.connect(db)
rows = con.execute("SELECT version, name FROM schema_migrations ORDER BY version").fetchall()
versions = {v: name for v, name in rows}
print("schema_migrations: " + ", ".join("%s:%s" % (v, versions[v]) for v in sorted(versions)))
if versions.get(22) != "record tags":
    sys.exit("migration 22 record tags was not applied")
max_v = max(versions)
print("schema max %s" % max_v)
got = con.execute("SELECT id, kind, status, fields_json FROM records ORDER BY id").fetchall()
pre = [line.rstrip("\n").split("|", 3) for line in open(pre_path) if line.strip()]
if [list(r) for r in got] != pre:
    sys.exit("fields or statuses changed across migration")
print("records preserved: %d" % len(got))
tasks = [r for r in got if r[1] == "task"]
docs = [r for r in got if r[1] in ("vision","persona","design","experience","decision","goal","memory")]
states = sorted({r[2] for r in tasks})
print("post-migration tasks=%d documents=%d statuses=%s" % (len(tasks), len(docs), ",".join(states)))
if len(states) < 3:
    sys.exit("expected at least 3 task statuses, saw %s" % states)

def stored_tags(fields_json):
    try:
        fields = json.loads(fields_json)
    except ValueError:
        return []
    items = fields.get("tags")
    if not isinstance(items, list):
        return []
    out = []
    for item in items:
        if not isinstance(item, str):
            continue
        tag = item.strip().lower()
        if tag and tag not in out:
            out.append(tag)
    return sorted(out)

indexed = {}
for _id, _kind, _status, fields in got:
    for tag in stored_tags(fields):
        indexed[tag] = indexed.get(tag, 0) + 1
expected = [{"name": name, "count": indexed[name]} for name in sorted(indexed, key=lambda n: (-indexed[n], n))]
body = json.load(open(tags_path))
seen = body.get("tags")
print("GET /v1/tags observed: %s" % json.dumps(seen, ensure_ascii=False))
print("tag index from stored fields (trim, lowercase, drop empty and non-strings, collapse duplicates): %s" % json.dumps(expected, ensure_ascii=False))
if seen != expected:
    sys.exit("GET /v1/tags does not match the index derived from stored fields")
board = json.load(open(board_path))
records = board.get("records")
if not isinstance(records, list):
    sys.exit("GET /v1/board has no records array")
pre_ids = [row[0] for row in pre]
board_ids = [rec.get("id") for rec in records if isinstance(rec, dict)]
missing = [rid for rid in pre_ids if rid not in board_ids]
if len(records) != len(pre_ids) or missing:
    sys.exit("GET /v1/board records %d != snapshot %d, missing %s" % (len(records), len(pre_ids), ",".join(missing)))
print("GET /v1/board records=%d ids match snapshot" % len(records))
print("weird tags kept in fields_json: scalar, array with spaces/tab/case, empty array, number, object")
PY
step_done

step "backup and restore"
"$HBOARD_BIN" backup --project default --out "$sandbox/backup.db"
[[ -f "$sandbox/backup.db" ]] || fail "backup file missing"
mkdir -p "$sandbox/home2"
cp -R "$HOME/." "$sandbox/home2/"
rm -f "$sandbox/home2/.hboard/default/board.db" \
    "$sandbox/home2/.hboard/default/board.db-wal" \
    "$sandbox/home2/.hboard/default/board.db-shm"
export HOME="$sandbox/home2"
pick_port
set_listen "$HOME"
"$HBOARD_BIN" restore --project default --from "$sandbox/backup.db"
db2="$HOME/.hboard/default/board.db"
[[ -f "$db2" ]] || fail "restore did not write a database"
start_daemon "$HBOARD_BIN" "$sandbox/logs/restored.log"
write_curl_config
code=$(api GET /v1/tags)
[[ "$code" == 200 ]] || fail "restored GET /v1/tags returned ${code}"
python3 - "$sandbox/tags-after.json" "$sandbox/api-body.json" "$db" "$db2" <<'PY'
import json, sqlite3, sys
a = json.load(open(sys.argv[1]))
b = json.load(open(sys.argv[2]))
if a != b:
    sys.exit("restored GET /v1/tags differs")
def counts(path):
    con = sqlite3.connect(path)
    tasks = con.execute("SELECT COUNT(*) FROM records WHERE kind='task'").fetchone()[0]
    docs = con.execute("SELECT COUNT(*) FROM records WHERE kind IN ('vision','persona','design','experience','decision','goal','memory')").fetchone()[0]
    fields = con.execute("SELECT id, fields_json FROM records ORDER BY id").fetchall()
    return tasks, docs, fields
if counts(sys.argv[3]) != counts(sys.argv[4]):
    sys.exit("restored counts or fields differ")
print("restore matches tasks/documents/fields and GET /v1/tags")
PY
stop_daemon
export HOME="$sandbox/home"
step_done

step "downgrade observations"
mkdir -p "$sandbox/home-old"
cp -R "$sandbox/home/." "$sandbox/home-old/"
rm -f "$sandbox/home-old/.hboard/default/board.db" \
    "$sandbox/home-old/.hboard/default/board.db-wal" \
    "$sandbox/home-old/.hboard/default/board.db-shm"
cp "$sandbox/pre-migration/board.db" "$sandbox/home-old/.hboard/default/board.db"
export HOME="$sandbox/home-old"
pick_port
set_listen "$HOME"
start_daemon "$V010_BIN" "$sandbox/logs/downgrade-old.log"
write_curl_config
code=$(api GET /v1/board)
[[ "$code" == 200 ]] || fail "0.1.0 on pre-migration copy: GET /v1/board returned ${code}"
stop_daemon
checkpoint_db "$HOME/.hboard/default/board.db"
assert_same_record_rows "$HOME/.hboard/default/board.db" "0.1.0 pre-migration"

mkdir -p "$sandbox/home-new"
cp -R "$sandbox/home/." "$sandbox/home-new/"
rm -f "$sandbox/home-new/.hboard/default/board.db-wal" \
    "$sandbox/home-new/.hboard/default/board.db-shm"
export HOME="$sandbox/home-new"
schema_before=$(sqlite3 "$HOME/.hboard/default/board.db" "SELECT COALESCE(MAX(version),0) FROM schema_migrations;")
digest_before=$(shasum -a 256 "$HOME/.hboard/default/board.db" | awk '{print $1}')
pick_port
set_listen "$HOME"
: >"$sandbox/logs/downgrade-new.log"
set +e
if [[ -n "${HEAVY_LOCK:-}" ]]; then
    lockf "$HEAVY_LOCK" bash -c '
        python3 -c "import os,sys; os.setsid(); os.execv(sys.argv[1], [sys.argv[1], \"daemon\"])" "$1" >"$2" 2>&1 &
        echo $! >"$3"
        sleep 1
    ' _ "$V010_BIN" "$sandbox/logs/downgrade-new.log" "$sandbox/daemon.pid"
    daemon_pid=$(cat "$sandbox/daemon.pid")
else
    "$V010_BIN" daemon >"$sandbox/logs/downgrade-new.log" 2>&1 &
    daemon_pid=$!
    sleep 1
fi
if kill -0 "$daemon_pid" 2>/dev/null; then
    # Give a slow refusal a moment, then treat a live process as a start.
    local_wait=0
    while kill -0 "$daemon_pid" 2>/dev/null && [[ "$local_wait" -lt 20 ]]; do
        if awk '/^listening on / { found=1 } END { exit !found }' "$sandbox/logs/downgrade-new.log"; then
            break
        fi
        sleep 0.1
        local_wait=$((local_wait + 1))
    done
fi
running=0
if kill -0 "$daemon_pid" 2>/dev/null; then
    running=1
fi
set -e
schema_after=$(sqlite3 "$HOME/.hboard/default/board.db" "SELECT COALESCE(MAX(version),0) FROM schema_migrations;")
digest_after=$(shasum -a 256 "$HOME/.hboard/default/board.db" | awk '{print $1}')
obs=$(python3 -c 'print(open("'"$sandbox"'/logs/downgrade-new.log").read()[-800:])')
echo "DOWNGRADE (post-migration) : running=${running} schema ${schema_before} -> ${schema_after}"
echo "$obs"
if [[ "$running" == 1 ]]; then
    echo "WARNING: 0.1.0 stayed up on the migrated database"
    stop_daemon
fi
if [[ "$digest_before" != "$digest_after" || "$schema_before" != "$schema_after" ]]; then
    echo "WARNING: 0.1.0 wrote the migrated database"
fi
if [[ "$running" == 0 ]]; then
    stop_daemon
fi

echo "CANDIDATE ON DOWNGRADE:"
HBOARD_URL="http://127.0.0.1:${PORT}" "$HBOARD_BIN" --help >"$sandbox/help.txt" 2>&1 || true
if grep -E -i 'downgrade|rollback|pre-migration' "$sandbox/help.txt" >/dev/null; then
    grep -E -i -n 'downgrade|rollback|pre-migration' "$sandbox/help.txt"
else
    echo "candidate --help: rien trouvé"
fi
{
    echo "-- docs --"
    grep -R -n -E -i 'downgrade|rollback|pre-migration' "$root/docs" || true
} >"$sandbox/downgrade-docs.txt"
if grep -E -i 'downgrade|rollback|pre-migration' "$sandbox/downgrade-docs.txt" >/dev/null; then
    grep -E -i 'downgrade|rollback|pre-migration' "$sandbox/downgrade-docs.txt"
else
    echo "rien trouvé"
fi
step_done

echo "SUMMARY"
echo "pre-migration schema ${pre_version}; candidate applied migration 22 (record tags) and later versions recorded above"
echo "normalized tags: see GET /v1/tags observed above"
echo "durations (seconds):"
cat "$sandbox/durations.txt"
echo "UPGRADE OK"
