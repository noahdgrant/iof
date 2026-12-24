#!/usr/bin/env bash
# Tests scripts/maven-from-sources.sh with the Maven the wrapper pins, on a project whose
# parent only a server on this computer has, which stands for two copies of Maven Central:
# while one answers 429 or 404 to everything, or gives another file, the build's downloads
# come from the other without a long wait, the next command asks that one first, and nothing
# is used without its recorded checksum, and --fetched asks no server. Only the wait between Maven's own tries is shortened. It needs the JDK, and the wrapper's Maven
# (scripts/fetch-maven.sh).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "$work"' EXIT
status=0

# Serves /<place>/...: a number answers that status to everything; wait answers 429 and asks
# for a minute; good and bad have the
# parent POM, each with its own name in it.
cat >"$work/server.py" <<'PY'
import hashlib, http.server, sys
work = sys.argv[1]
POM = ("<project><modelVersion>4.0.0</modelVersion><groupId>t</groupId><artifactId>parent</artifactId>"
       "<version>1</version><packaging>pom</packaging><name>{}</name></project>")

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        place = self.path.split("/")[1]
        pom = POM.format(place).encode()
        status, body = 404, b""
        if place.isdecimal():
            status = int(place)
        elif place == "wait":
            status = 429
        elif self.path.endswith("/t/parent/1/parent-1.pom"):
            status, body = 200, pom
        elif self.path.endswith("/t/parent/1/parent-1.pom.sha1"):
            status, body = 200, hashlib.sha1(pom).hexdigest().encode()
        with open(f"{work}/calls", "a") as calls:
            print(place, file=calls)
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        if place == "wait":
            self.send_header("Retry-After", "60")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass

httpd = http.server.HTTPServer(("127.0.0.1", 0), Handler)
with open(f"{work}/port", "w") as f:
    f.write(str(httpd.server_port))
httpd.serve_forever()
PY
mkfifo "$work/port"
python3 -I "$work/server.py" "$work" &
server=$!
# The server writes its port once it listens.
port="$(timeout 60 cat "$work/port")" || { echo "test-maven-from-sources: the server did not start" >&2; exit 1; }

# A project with the connector's Maven settings, whose parent only the server has.
mkdir -p "$work/project/.mvn"
cp connectors/lwm2m-leshan/.mvn/maven.config "$work/project/.mvn/"
cat >"$work/project/pom.xml" <<'XML'
<project><modelVersion>4.0.0</modelVersion>
  <parent><groupId>t</groupId><artifactId>parent</artifactId><version>1</version><relativePath/></parent>
  <artifactId>child</artifactId><packaging>pom</packaging></project>
XML

# run <record, use or fetched> <place>...: Maven reads the project, with an empty repository,
# or with what the last run left there when fetched; sets out, code, asked, the places asked,
# each once, and limited, the requests 429 answered.
run() {
  local arguments=()
  [ "$1" = use ] || arguments=("--$1")
  [ "$1" = fetched ] || rm -rf "$work/repository"
  shift
  : >"$work/calls"
  code=0
  # MAVEN_ARGS replaces what CI sets to keep the checks' builds offline.
  out="$(MAVEN_ARGS="-Dmaven.repo.local=$work/repository" IOF_MVNW="$PWD/connectors/lwm2m-leshan/mvnw" \
    IOF_MAVEN_CHECKSUMS="$work/checksums" IOF_MAVEN_SOURCES="$(printf "http://127.0.0.1:$port/%s " "$@")" \
    scripts/maven-from-sources.sh "${arguments[@]}" -f "$work/project/pom.xml" \
    -Daether.connector.http.retryHandler.interval=1 validate 2>&1)" || code=$?
  asked="$(uniq "$work/calls" | tr '\n' ' ')"
  limited="$(grep -c '^429$' "$work/calls" || true)"
}
fail() { echo "test-maven-from-sources: $1" >&2; echo "$out" >&2; status=1; }
# passes <case> <places asked>: the last run used the good parent.
passes() {
  [ "$code" = 0 ] || fail "$1: exit $code, want 0"
  [ "${asked% }" = "$2" ] || fail "$1: asked '$asked', want '$2'"
  grep -q '<name>good</name>' "$work/repository/t/parent/1/parent-1.pom" || fail "$1: not the good parent"
}

run use good
[ "$code" != 0 ] || fail "an artifact with no recorded checksum: exit 0"
grep -q "prefetch-maven.sh --record" <<<"$out" || fail "an artifact with no recorded checksum: does not say how to record it"

run record 429 good
passes "recording" "429 good"
grep -q ' t/parent/1/parent-1.pom$' "$work/checksums/checksums.sha256" || fail "recording: the parent has no checksum"

run use good 429
passes "two places" "good"
run use 429 good
passes "one place limits" "429 good"
[ "$limited" = 3 ] || fail "one place limits: asked it $limited times with another place left, want 3"
began=$SECONDS
run use wait good
passes "one place asks for a minute" "wait good"
[ $((SECONDS - began)) -lt 50 ] || fail "one place asks for a minute: waited with another place left"
export IOF_MAVEN_WORKED="$work/worked"
run use 429 good
passes "the first command" "429 good"
run use 429 good
passes "the next command" "good"
run use good 429
passes "the place that worked is first already" "good"
echo "http://127.0.0.1:$port/404" >"$IOF_MAVEN_WORKED"
run use good 404
passes "the place that worked fails later" "404 good"
unset IOF_MAVEN_WORKED
run use 429
[ "$code" != 0 ] || fail "the only place limits: exit 0"
[ "$limited" = 9 ] || fail "the only place limits: asked it $limited times, want the nine of maven.config"
run use 404 good
passes "one place says not found" "404 good"
run use bad good
passes "one place gives another file" "bad good"
run use bad
[ "$code" != 0 ] || fail "another file: exit 0"
grep -q "checksum mismatch" <<<"$out" || fail "another file: does not say why"
run use 429 404
[ "$code" != 0 ] || fail "no place has it: exit 0"
# refuses <case>: the last run failed, after one try, and asked no place.
refuses() {
  [ "$code" != 0 ] || fail "$1: exit 0"
  [ -z "$asked" ] || fail "$1: asked '$asked'"
  [ "$(grep -c "maven-from-sources: Maven failed" <<<"$out")" = 1 ] || fail "$1: did not try once"
}
run fetched good
refuses "nothing fetched"
run use good
run fetched good
passes "what was fetched" ""
echo changed >>"$work/repository/t/parent/1/parent-1.pom"
run fetched good good
refuses "a fetched file that changed"
[ -e "$work/repository/t/parent/1/parent-1.pom" ] || fail "a fetched file that changed: deleted it"
run use good
: >"$work/checksums/checksums.sha256"
run fetched good
refuses "a fetched file with no recorded checksum"

exit "$status"
