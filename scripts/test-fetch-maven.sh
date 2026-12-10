#!/usr/bin/env bash
# Tests scripts/fetch-maven.sh against a copy of the Leshan connector's stock wrapper, with
# a fake wget in place of Maven Central: a download that fails once and then works lets it
# go on, one that keeps failing fails it with the URL, and a 404 or a checksum mismatch
# fails at once.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
dist=https://repo.invalid/maven2/org/apache/maven/apache-maven/3.9.9/apache-maven-3.9.9-bin.zip

# The wrapper asks for the .tar.gz when unzip is missing, so the fake serves what it asks for.
format=zip url="$dist"
command -v unzip >/dev/null || { format=tar.gz && url="${dist%.zip}.tar.gz"; }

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

# wget that fails the first $FAKE_FAILS calls as wget does, saying $FAKE_ERROR and exiting
# $FAKE_EXIT, then serves $FAKE_ARCHIVE. Each call adds a line to $FAKE_CALLS.
mkdir "$work/bin"
cat >"$work/bin/wget" <<'SH'
#!/bin/sh
echo "$*" >>"$FAKE_CALLS"
if [ "$(wc -l <"$FAKE_CALLS")" -le "$FAKE_FAILS" ]; then
  echo "$FAKE_ERROR" >&2
  exit "$FAKE_EXIT"
fi
while [ "$1" != -O ]; do shift; done
cp "$FAKE_ARCHIVE" "$2"
SH
chmod +x "$work/bin/wget"

refused="Connecting to repo.invalid... failed: Connection refused."
# run <fails> <archive> <error> <exit>: fetch Maven with a fresh wrapper home; sets out,
# code and calls.
run() {
  rm -rf "$work/connector" "$work/m2" "$work/calls" && mkdir -p "$work/connector/.mvn/wrapper"
  : >"$work/calls"
  cp connectors/lwm2m-leshan/mvnw "$work/connector/"
  printf 'distributionUrl=%s\ndistributionSha256Sum=%s\n' "$dist" "$good_sha" \
    >"$work/connector/.mvn/wrapper/maven-wrapper.properties"
  code=0
  out="$(PATH="$work/bin:$PATH" MAVEN_USER_HOME="$work/m2" IOF_MAVEN_RETRY_WAIT=0 \
    FAKE_CALLS="$work/calls" FAKE_FAILS="$1" FAKE_ARCHIVE="$work/$2.$format" \
    FAKE_ERROR="$3" FAKE_EXIT="$4" \
    scripts/fetch-maven.sh "$work/connector" 2>&1)" || code=$?
  calls="$(wc -l <"$work/calls")"
}
fail() { echo "test-fetch-maven: $1" >&2; echo "$out" >&2; status=1; }

run 1 good "$refused" 4
[ "$code" = 0 ] || fail "a download that fails once: exit $code, want 0"
[ "$calls" = 2 ] || fail "a download that fails once: $calls downloads, want 2"
grep -q "^fake maven$" <<<"$out" || fail "a download that fails once: Maven did not run"

run 1 good "2026-12-05 12:00:00 ERROR 503: Service Unavailable." 8
[ "$code" = 0 ] || fail "a 503 once: exit $code, want 0"
[ "$calls" = 2 ] || fail "a 503 once: $calls downloads, want 2"

run 1 good "2026-12-05 12:00:00 ERROR 429: Too Many Requests." 8
[ "$code" = 0 ] || fail "a 429 once: exit $code, want 0"
[ "$calls" = 2 ] || fail "a 429 once: $calls downloads, want 2"

run 99 good "$refused" 4
[ "$code" != 0 ] || fail "a download that keeps failing: exit 0"
[ "$calls" = 3 ] || fail "a download that keeps failing: $calls downloads, want 3"
grep -q "fetch-maven.sh: .*3 tries.*$url" <<<"$out" || fail "a download that keeps failing: no message with the URL"

run 99 good "2026-12-05 12:00:00 ERROR 404: Not Found." 8
[ "$code" != 0 ] || fail "a 404: exit 0"
[ "$calls" = 1 ] || fail "a 404: $calls downloads, want 1"
grep -q "fetch-maven.sh: .*404.*$url" <<<"$out" || fail "a 404: no message with the status and the URL"

run 0 bad "" 0
[ "$code" != 0 ] || fail "a checksum mismatch: exit 0"
[ "$calls" = 1 ] || fail "a checksum mismatch: $calls downloads, want 1"

exit "$status"
