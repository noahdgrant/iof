#!/usr/bin/env bash
# Tests agent/download.cmake, through which every CMake build of the agent and its samples
# downloads, against a server on this computer that refuses a given number of requests with
# a given status before it answers: a 408, 429 or 5xx is tried again, and a 404, a wrong hash
# or a refusal that stays fails the build. Then a project declares an archive through it
# and FetchContent unpacks it. The wait between tries is set to nothing. Needs cmake and
# python3.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "$work"' EXIT
status=0
export IOF_RETRY_WAIT=0
# Whether the output holds `text`. CMake wraps a long message across lines, so the
# whitespace is joined first.
said() { tr -s ' \n' '  ' <<<"$out" | grep -qF -- "$1"; }

# The archive the server holds: one file, in a folder, as a release archive has it.
mkdir -p "$work/archive/thing-1"
echo "the archive's file" >"$work/archive/thing-1/file.txt"
tar -C "$work/archive" -czf "$work/thing-1.tar.gz" thing-1
sha256="$(sha256sum "$work/thing-1.tar.gz" | cut -d' ' -f1)"

# The server: GET /thing-1.tar.gz is refused <refusals> times with <status>, then answered
# with the archive; anything else is a 404. Each answer's status goes to <log>.
cat >"$work/server.py" <<'PY'
import http.server, sys
refusals, code, archive, log, port = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], sys.argv[4], sys.argv[5]
seen = 0

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        global seen
        answer, body = 404, b""
        if self.path == "/thing-1.tar.gz":
            seen += 1
            answer = code if seen <= refusals else 200
            if answer == 200:
                with open(archive, "rb") as f:
                    body = f.read()
        with open(log, "a") as f:
            print(answer, file=f)
        self.send_response(answer)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass

httpd = http.server.HTTPServer(("127.0.0.1", 0), Handler)
with open(port, "w") as f:
    f.write(str(httpd.server_port))
httpd.serve_forever()
PY

# start <refusals> <status>: a fresh server; sets url, the archive's address on it.
start() {
  stop
  rm -f "$work/port" && : >"$work/log"
  mkfifo "$work/port"
  python3 -I "$work/server.py" "$1" "$2" "$work/thing-1.tar.gz" "$work/log" "$work/port" &
  server=$!
  # The server writes its port once it listens.
  port="$(timeout 60 cat "$work/port")" || { echo "test-download-cmake: the server did not start" >&2; exit 1; }
  url="http://127.0.0.1:$port/thing-1.tar.gz"
}
stop() {
  [ -z "$server" ] || { kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; }
  server=""
}

cat >"$work/download.cmake" <<CMAKE
cmake_minimum_required(VERSION 3.16)
include($PWD/agent/download.cmake)
iof_download("\${URL}" "\${SHA256}" "\${FILE}")
CMAKE

# download <url> <sha256> [<variable>=<value>...]: iof_download into a fresh file; sets out,
# code and answers, the statuses the server gave.
download() {
  local url=$1 hash=$2
  shift 2
  rm -rf "$work/out"
  code=0
  out="$(env "$@" cmake -DURL="$url" -DSHA256="$hash" -DFILE="$work/out/thing-1.tar.gz" \
    -P "$work/download.cmake" 2>&1)" || code=$?
  answers="$(tr '\n' ' ' <"$work/log")"
}
fail() { echo "test-download-cmake: $1" >&2; echo "$out" >&2; status=1; }
# got_archive <case>: the archive is in place, whole.
got_archive() {
  cmp -s "$work/thing-1.tar.gz" "$work/out/thing-1.tar.gz" || fail "$1: the archive is not in place"
}
# got_nothing <case>: nothing is left where the archive would be.
got_nothing() {
  [ -z "$(ls -A "$work/out" 2>/dev/null)" ] || fail "$1: left $(ls -A "$work/out")"
}

for refusal in 408 429 500 502 503 504; do
  start 2 "$refusal"
  download "$url" "$sha256"
  [ "$code" = 0 ] || fail "two ${refusal}s: exit $code, want 0"
  [ "$answers" = "$refusal $refusal 200 " ] || fail "two ${refusal}s: answered $answers"
  got_archive "two ${refusal}s"
  said "try 1 of 4 failed" || fail "two ${refusal}s: the failure is not said"
done

start 99 503
download "$url" "$sha256" IOF_RETRY_TRIES=3
[ "$code" != 0 ] || fail "a 503 that stays: exit 0"
[ "$answers" = "503 503 503 " ] || fail "a 503 that stays: answered $answers, want three 503s"
said "gave up after 3 tries" || fail "a 503 that stays: it did not say it gave up"
got_nothing "a 503 that stays"

for refusal in 403 404; do
  start 1 "$refusal"
  download "$url" "$sha256"
  [ "$code" != 0 ] || fail "a $refusal: exit 0"
  [ "$answers" = "$refusal " ] || fail "a $refusal: answered $answers, want one $refusal"
  said "HTTP $refusal" || fail "a $refusal: it did not say $refusal"
  got_nothing "a $refusal"
done

start 0 200
download "$url" "$(printf '0%.0s' {1..64})"
[ "$code" != 0 ] || fail "a wrong hash: exit 0"
[ "$answers" = "200 " ] || fail "a wrong hash: answered $answers, want one 200"
said "not the pinned" || fail "a wrong hash: it did not say so"
got_nothing "a wrong hash"

# An archive already in place with the hash is used with no request.
start 0 200
mkdir -p "$work/kept"
cp "$work/thing-1.tar.gz" "$work/kept/"
code=0
out="$(cmake -DURL="$url" -DSHA256="$sha256" -DFILE="$work/kept/thing-1.tar.gz" \
  -P "$work/download.cmake" 2>&1)" || code=$?
[ "$code" = 0 ] || fail "an archive in place: exit $code"
[ ! -s "$work/log" ] || fail "an archive in place: asked the server $(tr '\n' ' ' <"$work/log")"

# Nothing listens: no connection, tried again, then given up.
start 0 200
closed="$url"
stop
download "$closed" "$sha256" IOF_RETRY_TRIES=2
[ "$code" != 0 ] || fail "nothing listening: exit 0"
said "gave up after 2 tries" || fail "nothing listening: it did not say it gave up"
got_nothing "nothing listening"

# A project declares the archive through iof_fetch_declare, after one 503, and FetchContent
# unpacks it; with FETCHCONTENT_SOURCE_DIR_THING set, nothing is downloaded.
mkdir "$work/project"
cat >"$work/project/CMakeLists.txt" <<CMAKE
cmake_minimum_required(VERSION 3.16)
project(t NONE)
include($PWD/agent/download.cmake)
iof_fetch_declare(thing URL "\${THING_URL}" URL_HASH SHA256=$sha256 SOURCE_SUBDIR none)
FetchContent_MakeAvailable(thing)
file(READ "\${thing_SOURCE_DIR}/file.txt" text)
message(STATUS "thing: \${text}")
CMAKE
start 1 503
code=0
out="$(cmake -S "$work/project" -B "$work/project-build" -DTHING_URL="$url" 2>&1)" || code=$?
[ "$code" = 0 ] || fail "a project: exit $code"
said "thing: the archive's file" || fail "a project: the archive was not unpacked"
[ "$(tr '\n' ' ' <"$work/log")" = "503 200 " ] || fail "a project: answered $(tr '\n' ' ' <"$work/log")"

start 0 200
code=0
out="$(cmake -S "$work/project" -B "$work/project-local" -DTHING_URL="$url" \
  -DFETCHCONTENT_SOURCE_DIR_THING="$work/archive/thing-1" 2>&1)" || code=$?
[ "$code" = 0 ] || fail "sources given: exit $code"
[ ! -s "$work/log" ] || fail "sources given: asked the server $(tr '\n' ' ' <"$work/log")"
stop

[ "$status" != 0 ] || echo "download.cmake: tries again each failure that can pass, and no other"
exit "$status"
