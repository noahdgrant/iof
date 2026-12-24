#!/usr/bin/env bash
# Tests scripts/fetch-maven.sh with a copy of the Leshan connector's stock wrapper and no
# Maven installed, as in a CI job whose Maven cache is gone, against a server on this
# computer that stands for two copies of Maven Central: while one answers 429 or 404, or
# gives another file, Maven comes from the other; while the only one answers 429 for some
# minutes, the script waits it out; and a file with another checksum than the pinned one is
# never installed. scripts/test-fetch-pinned.sh tests the waits.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "$work"' EXIT
status=0
dist=https://repo.invalid/maven2/org/apache/maven/apache-maven/3.9.9/apache-maven-3.9.9-bin.zip
path=org/apache/maven/apache-maven/3.9.9/apache-maven-3.9.9-bin

# The wrapper asks for the .tar.gz when unzip is missing, so the server has what it asks for.
format=zip
command -v unzip >/dev/null || format=tar.gz

# A Maven distribution whose mvn says who it is, and one with other bytes.
python3 -I - "$work" "$format" <<'PY'
import io, sys, tarfile, zipfile
work, fmt = sys.argv[1], sys.argv[2]
for name, says in (("good", "fake maven"), ("bad", "tampered maven")):
    script = f"#!/bin/sh\necho {says}\n".encode()
    if fmt == "zip":
        with zipfile.ZipFile(f"{work}/{name}.{fmt}", "w") as z:
            mvn = zipfile.ZipInfo("apache-maven-3.9.9/bin/mvn")
            mvn.external_attr = 0o100755 << 16
            z.writestr(mvn, script)
    else:
        with tarfile.open(f"{work}/{name}.{fmt}", "w:gz") as t:
            mvn = tarfile.TarInfo("apache-maven-3.9.9/bin/mvn")
            mvn.mode, mvn.size = 0o755, len(script)
            t.addfile(mvn, io.BytesIO(script))
PY
good_sha="$(sha256sum "$work/good.$format" | cut -d' ' -f1)"

# Serves /<place>/maven2/... as the place answers: good and bad, the archive of that name;
# a number, that status; limited, 429 to the first seven requests and then the archive, which
# is how a limit of some minutes looks with the waits of scripts/fetch-pinned.py. Each
# request adds its place to the log.
cat >"$work/server.py" <<'PY'
import http.server, sys
work, fmt, path = sys.argv[1:]
limited = 0

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        global limited
        place = self.path.split("/")[1]
        status, name = 200, place
        if self.path != f"/{place}/maven2/{path}.{fmt}":
            status = 400
        elif place.isdecimal():
            status = int(place)
        elif place == "limited":
            limited += 1
            status, name = (429, None) if limited <= 7 else (200, "good")
        with open(f"{work}/calls", "a") as calls:
            print(place, file=calls)
        body = b""
        if status == 200:
            with open(f"{work}/{name}.{fmt}", "rb") as archive:
                body = archive.read()
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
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
python3 -I "$work/server.py" "$work" "$format" "$path" &
server=$!
# The server writes its port once it listens.
port="$(timeout 60 cat "$work/port")" || { echo "test-fetch-maven: the server did not start" >&2; exit 1; }
mkdir -p "$work/connector/.mvn/wrapper"
cp connectors/lwm2m-leshan/mvnw "$work/connector/"
printf 'distributionUrl=%s\ndistributionSha256Sum=%s\n' "$dist" "$good_sha" \
  >"$work/connector/.mvn/wrapper/maven-wrapper.properties"

# fetch <place>...: fetch Maven from these places; sets out, code and calls, the places
# asked in turn. run <place>... does it with no Maven installed.
fetch() {
  : >"$work/calls"
  code=0
  out="$(MAVEN_USER_HOME="$work/m2" IOF_FETCH_RETRY_WAIT=0 \
    IOF_MAVEN_SOURCES="$(printf "http://127.0.0.1:$port/%s/maven2 " "$@")" \
    scripts/fetch-maven.sh "$work/connector" 2>&1)" || code=$?
  calls="$(tr '\n' ' ' <"$work/calls")"
}
run() {
  rm -rf "$work/m2" && mkdir "$work/m2"
  fetch "$@"
}
fail() { echo "test-fetch-maven: $1" >&2; echo "$out" >&2; status=1; }
# runs_maven <case> <places asked>: the pinned Maven is installed and ran.
runs_maven() {
  [ "$code" = 0 ] || fail "$1: exit $code, want 0"
  [ "${calls% }" = "$2" ] || fail "$1: asked '$calls', want '$2'"
  grep -q "^fake maven$" <<<"$out" || fail "$1: Maven did not run"
}
# refuses <case> <places asked> <text said>: nothing was installed.
refuses() {
  [ "$code" != 0 ] || fail "$1: exit 0"
  [ "${calls% }" = "$2" ] || fail "$1: asked '$calls', want '$2'"
  grep -q "$3" <<<"$out" || fail "$1: did not say '$3'"
  [ -z "$(find "$work/m2" -name mvn)" ] || fail "$1: installed a Maven"
}

run good 429
runs_maven "two good places" "good"
fetch 429 429
runs_maven "Maven installed already" ""
run 429 good
runs_maven "one place limits" "429 good"
run 404 good
runs_maven "one place says not found" "404 good"
run bad good
runs_maven "one place gives another file" "bad good"
run limited
runs_maven "a limit of some minutes" "limited limited limited limited limited limited limited limited"
run 429
refuses "a limit that stays" "429 429 429 429 429 429 429 429" "gave up after 8 tries: .*$path.$format"
run 404
refuses "not found" "404 404 404" "gave up after 3 tries: .*$path.$format"
run bad
refuses "another file" "bad" "not the pinned $good_sha"

exit "$status"
