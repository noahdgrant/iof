#!/usr/bin/env bash
# Tests scripts/publish-maven.sh with the real Maven, gpg and publishing plugin, a key made
# here, and a server on this computer in place of the Central Portal: what
# scripts/prefetch-maven.sh downloads is all a publish uses, it signs and uploads the jar, its
# sources, its javadoc and its POM, and it uploads nothing when a file Maven uses is missing,
# is another one or has no recorded checksum. Nothing leaves this computer, and no real key or
# credential is read. scripts/test-publish-maven.sh tests what it does without its secrets.
#
# It needs the JDK, gpg, and the wrapper's Maven (scripts/fetch-maven.sh). Where MAVEN_ARGS has
# --offline, as in CI, scripts/prefetch-maven.sh must have run; elsewhere this runs it.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
unset MAVEN_CENTRAL_USERNAME MAVEN_CENTRAL_PASSWORD MAVEN_GPG_PRIVATE_KEY MAVEN_GPG_PASSPHRASE
if [[ " ${MAVEN_ARGS:-} " != *" --offline "* ]]; then
  scripts/prefetch-maven.sh --release
fi
work="$(mktemp -d)"
server=""
export GNUPGHOME="$work/gnupg"
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  gpgconf --kill gpg-agent 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
status=0

# The Portal, as far as the plugin asks it: takes a bundle, and says it is published.
cat >"$work/portal.py" <<'PY'
import http.server, json, sys
work = sys.argv[1]

class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"] or 0))
        path = self.path.split("?")[0]
        with open(f"{work}/calls", "a") as calls:
            print(path, file=calls)
        if path.endswith("/upload"):
            # The one file of the form, a zip: from its first entry to its end record.
            with open(f"{work}/bundle.zip", "wb") as bundle:
                end = body.rindex(b"PK\x05\x06") + 22
                bundle.write(body[body.index(b"PK\x03\x04"):end])
            return self.reply(201, b"deployment-1")
        self.reply(200, json.dumps({"deploymentId": "deployment-1", "deploymentName": "test",
                                    "deploymentState": "PUBLISHED", "purls": []}).encode())

    def do_GET(self):
        with open(f"{work}/calls", "a") as calls:
            print("GET", self.path, file=calls)
        self.reply(404, b"")

    def reply(self, status, body):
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
python3 -I "$work/portal.py" "$work" &
server=$!
# The server writes its port once it listens.
port="$(timeout 60 cat "$work/port")" || { echo "test-publish-maven-run: the server did not start" >&2; exit 1; }

mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --pinentry-mode loopback --passphrase throwaway \
  --quick-generate-key 'IoF test <test@example.invalid>' rsa2048 sign never
key="$(gpg --batch --quiet --pinentry-mode loopback --passphrase throwaway --armor --export-secret-keys)"
version="$(sed -n '/<artifactId>iof-connector-leshan</{n;s/.*<version>\(.*\)<.*/\1/p;q;}' connectors/lwm2m-leshan/pom.xml)"
recorded=connectors/lwm2m-leshan/.mvn/checksums/checksums.sha256
# One of what the plugin uploads with, which no other plugin or library here uses.
jar='org/apache/httpcomponents/client5/httpclient5/.*\.jar$'
grep -q "  $jar" "$recorded" || { echo "test-publish-maven-run: $recorded has no $jar" >&2; exit 1; }

# publish <directory of the recorded checksums> [<Maven argument>]: sets out, code and calls.
# MAVEN_ARGS keeps what it has, such as where the repository is, but for --offline, with which
# Maven skips the upload.
publish() {
  local arguments=" ${2:-} ${MAVEN_ARGS:-} "
  arguments="${arguments// --offline / } -DcentralBaseUrl=http://127.0.0.1:$port"
  : >"$work/calls"
  rm -rf "$work/bundle.zip" connectors/lwm2m-leshan/target
  code=0
  out="$(MAVEN_ARGS="$arguments" IOF_MAVEN_CHECKSUMS="$1" IOF_MAVEN_REPOSITORY="file://$work/nothing" \
    MAVEN_CENTRAL_USERNAME=test MAVEN_CENTRAL_PASSWORD=test \
    MAVEN_GPG_PRIVATE_KEY="$key" MAVEN_GPG_PASSPHRASE=throwaway \
    scripts/publish-maven.sh "$version" 2>&1)" || code=$?
  calls="$(cat "$work/calls")"
}
fail() { echo "test-publish-maven-run: $1" >&2; echo "$out" >&2; status=1; }
# refused <case> <text Maven must say>: the last publish signed and uploaded nothing.
refused() {
  [ "$code" != 0 ] || fail "$1: exit 0"
  [ -z "$calls" ] || fail "$1: asked the Portal: $calls"
  [ -z "$(find connectors/lwm2m-leshan/target -name '*.asc' 2>/dev/null)" ] || fail "$1: signed"
  grep -q -- "$2" <<<"$out" || fail "$1: does not say '$2'"
}

publish "$PWD/$(dirname "$recorded")"
[ "$code" = 0 ] || fail "a publish: exit $code"
[ "$calls" = $'/api/v1/publisher/upload\n/api/v1/publisher/status' ] || fail "a publish: asked '$calls'"
if [ -s "$work/bundle.zip" ]; then
  unzip -q "$work/bundle.zip" -d "$work/bundle"
  for file in .pom .jar -sources.jar -javadoc.jar; do
    file="$work/bundle/io/github/noahdgrant/iof-connector-leshan/$version/iof-connector-leshan-$version$file"
    gpg --batch --quiet --verify "$file.asc" "$file" 2>/dev/null || fail "a publish: no signed $(basename "$file")"
  done
fi

mkdir "$work/unrecorded" "$work/other"
grep -v "  $jar" "$recorded" >"$work/unrecorded/checksums.sha256"
publish "$work/unrecorded"
refused "a file with no recorded checksum" "httpclient5"
sed "\\,  $jar,s/^[0-9a-f]*/$(printf '%064d' 0)/" "$recorded" >"$work/other/checksums.sha256"
publish "$work/other"
refused "another file than the recorded one" "httpclient5.*checksum mismatch"
publish "$PWD/$(dirname "$recorded")" "-Dmaven.repo.local=$work/empty"
refused "nothing fetched before" "If a file is missing, run what downloads it first"
[ -z "$(find "$work/empty" -name '*.jar' -o -name '*.pom')" ] || fail "nothing fetched before: downloaded"

rm -rf connectors/lwm2m-leshan/target
[ "$status" = 0 ] && echo "publish maven: signed and uploaded once, only with files that have their recorded checksum"
exit "$status"
