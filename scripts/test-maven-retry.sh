#!/usr/bin/env bash
# Tests the retry settings in connectors/lwm2m-leshan/.mvn/maven.config with the Maven the wrapper
# pins, against a repository on this computer that answers as Maven Central does when it
# throttles: Maven outlasts eight refusals and gives up at the ninth. Only the wait between
# tries is shortened. It needs the JDK, and the wrapper's Maven (scripts/fetch-maven.sh).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "$work"' EXIT
status=0

# A repository holding one parent POM. It refuses the first <refusals> requests for it with
# <status>, and writes each such request's status to <log>.
cat >"$work/repository.py" <<'PY'
import http.server, sys
refusals, code, log, port = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], sys.argv[4]
pom = (b"<project><modelVersion>4.0.0</modelVersion><groupId>t</groupId>"
       b"<artifactId>parent</artifactId><version>1</version><packaging>pom</packaging></project>")
seen = 0

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        global seen
        if not self.path.endswith("/parent-1.pom"):
            return self.reply(404, b"")
        seen += 1
        answer = code if seen <= refusals else 200
        with open(log, "a") as f:
            print(answer, file=f)
        self.reply(answer, pom if answer == 200 else b"")

    def reply(self, answer, body):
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

# A project with the connector's Maven settings, whose parent only that repository has.
mkdir -p "$work/project/.mvn"
cp connectors/lwm2m-leshan/.mvn/maven.config "$work/project/.mvn/"
cat >"$work/project/pom.xml" <<'XML'
<project><modelVersion>4.0.0</modelVersion>
  <parent><groupId>t</groupId><artifactId>parent</artifactId><version>1</version><relativePath/></parent>
  <artifactId>child</artifactId><packaging>pom</packaging></project>
XML

# run <refusals> <status>: resolve the project against a fresh repository and an empty local
# one; sets out, code and requests.
run() {
  rm -rf "$work/local" "$work/log" "$work/port" && : >"$work/log"
  mkfifo "$work/port"
  python3 -I "$work/repository.py" "$1" "$2" "$work/log" "$work/port" &
  server=$!
  # The server writes its port once it listens.
  port="$(timeout 60 cat "$work/port")" || { echo "test-maven-retry: the repository did not start" >&2; exit 1; }
  printf '<settings><mirrors><mirror><id>test</id><mirrorOf>*</mirrorOf><url>http://127.0.0.1:%s</url></mirror></mirrors></settings>\n' \
    "$port" >"$work/settings.xml"
  code=0
  # Without MAVEN_ARGS, which CI sets to keep the checks' builds offline.
  out="$(env -u MAVEN_ARGS connectors/lwm2m-leshan/mvnw --batch-mode -f "$work/project/pom.xml" \
    -s "$work/settings.xml" -Dmaven.repo.local="$work/local" \
    -Daether.connector.http.retryHandler.interval=1 validate 2>&1)" || code=$?
  kill "$server" && wait "$server" 2>/dev/null || true
  server=""
  requests="$(tr '\n' ' ' <"$work/log")"
}
fail() { echo "test-maven-retry: $1" >&2; echo "$out" >&2; status=1; }

for refusal in 429 503; do
  run 8 "$refusal"
  [ "$code" = 0 ] || fail "eight ${refusal}s: exit $code, want 0"
  want="$(printf "$refusal %.0s" 1 2 3 4 5 6 7 8)200 "
  [ "$requests" = "$want" ] || fail "eight ${refusal}s: answered $requests, want $want"
done

run 99 429
[ "$code" != 0 ] || fail "a 429 that stays: exit 0"
[ "$requests" = "429 429 429 429 429 429 429 429 429 " ] || fail "a 429 that stays: answered $requests, want nine 429s"
grep -q "429" <<<"$out" || fail "a 429 that stays: Maven did not say 429"

exit "$status"
