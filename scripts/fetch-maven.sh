#!/usr/bin/env bash
# Installs the Maven a connector's stock Maven wrapper pins, from whichever place in
# scripts/maven-sources.txt has it, so that Maven Central throttling or dropping a download
# does not fail the checks. connectors/lwm2m-leshan/mvnw stays the stock script, so it can
# be regenerated.
#
#   scripts/fetch-maven.sh <dir>    <dir> holds mvnw and .mvn/wrapper/maven-wrapper.properties
#
# The wrapper downloads Maven once, checks its checksum and installs it under
# MAVEN_USER_HOME (~/.m2 when unset); with Maven installed, it downloads nothing. It
# downloads with wget, so this script puts a wget of its own first on the wrapper's PATH,
# which fetches the file with scripts/fetch-pinned.py: from each place in turn, then again
# after a wait, as that script says, and only with the checksum the wrapper's properties pin.
# IOF_MAVEN_SOURCES, a list of URLs separated by spaces, replaces the places, for a test.
# Exits 0 once Maven runs, and otherwise as the wrapper did.
set -euo pipefail
dir="${1:?usage: scripts/fetch-maven.sh <dir holding mvnw>}"
scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin="$(mktemp -d)"
trap 'rm -rf "$bin"' EXIT
cd "$dir"
properties=.mvn/wrapper/maven-wrapper.properties
IOF_MAVEN_SHA256="$(sed -n 's/^distributionSha256Sum=//p' "$properties" | tr -d '[:space:]')"
if [ -z "$IOF_MAVEN_SHA256" ]; then
  echo "scripts/fetch-maven.sh: $dir/$properties has no distributionSha256Sum" >&2
  exit 1
fi
IOF_MAVEN_SOURCES="${IOF_MAVEN_SOURCES:-$(grep -v '^#' "$scripts/maven-sources.txt" | tr '\n' ' ')}"
export IOF_MAVEN_SHA256 IOF_MAVEN_SOURCES IOF_FETCH_PINNED="$scripts/fetch-pinned.py"
cat >"$bin/wget" <<'SH'
#!/usr/bin/env bash
# wget as the Maven wrapper calls it: [--quiet] <url> -O <file>
set -euo pipefail
while [ "$1" != -O ]; do url="$1" && shift; done
file="$2" path="${url#*/maven2/}"
read -ra sources <<<"$IOF_MAVEN_SOURCES"
urls=("${sources[@]/%//$path}")
exec python3 -I "$IOF_FETCH_PINNED" "${urls[0]}" "$IOF_MAVEN_SHA256" "$file" "${urls[@]:1}"
SH
chmod +x "$bin/wget"
code=0
PATH="$bin:$PATH" ./mvnw --version || code=$?
exit "$code"
