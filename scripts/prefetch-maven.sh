#!/usr/bin/env bash
# Downloads everything CI's Maven builds use into Maven's repository, so that CI can save it
# and then run them with --offline: the Leshan connector and the Android BLE gateway as
# their parts of the checks build them, and what the end-to-end test asks of the connector.
# It runs the same Maven commands, because some plugins fetch what they need only as
# they run, which `dependency:go-offline` misses. No test runs: no test has the tag that
# is asked for.
#
#   scripts/prefetch-maven.sh [--record]
#
# It downloads from the places scripts/maven-sources.txt lists, the next when one fails, and
# every artifact must have its checksum in connectors/lwm2m-leshan/.mvn/checksums
# (scripts/maven-from-sources.sh). After a change of a version in a pom.xml, or a command
# added here, --record writes that file anew from what it downloads into an empty
# repository: read its diff, and commit it with the change.
#
# MAVEN_ARGS reaches every command, such as -Dmaven.repo.local=<dir> for another repository.
# It needs the JDK connectors/lwm2m-leshan/.java-version names, and leaves no target/ behind.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mvn=("$PWD/scripts/maven-from-sources.sh")
# So that one place that limits is waited for once, not at every command.
export IOF_MAVEN_WORKED="$work/worked"
case "${1:-}" in
"") ;;
--record)
  mvn+=(--record)
  checksums="$PWD/connectors/lwm2m-leshan/.mvn/checksums/checksums.sha256"
  export IOF_MAVEN_CHECKSUMS="$work/checksums" MAVEN_ARGS="-Dmaven.repo.local=$work/repository"
  ;;
*)
  echo "usage: scripts/prefetch-maven.sh [--record]" >&2
  exit 2
  ;;
esac
none=-Dgroups=iof-prefetch-runs-no-test
scripts/fetch-maven.sh connectors/lwm2m-leshan
(
  cd connectors/lwm2m-leshan
  "${mvn[@]}" "$none" clean verify
  "${mvn[@]}" --quiet -DforceStdout help:evaluate -Dexpression=project.version >/dev/null
  "${mvn[@]}" -P release -Dgpg.skip=true -DskipTests clean verify
  "${mvn[@]}" test-compile dependency:build-classpath -Dmdep.outputFile="$work/classpath"
  "${mvn[@]}" clean
)
(
  cd connectors/ble-android
  "${mvn[@]}" "$none" clean verify
  "${mvn[@]}" clean
)
if [ -n "${checksums:-}" ]; then
  mkdir -p "$(dirname "$checksums")"
  LC_ALL=C sort -k 2 "$work/checksums/checksums.sha256" >"$checksums"
  echo "scripts/prefetch-maven.sh: recorded $(wc -l <"$checksums") checksums in $checksums"
fi
