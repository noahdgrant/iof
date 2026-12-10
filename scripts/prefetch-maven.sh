#!/usr/bin/env bash
# Downloads everything CI's Maven builds use into Maven's repository, so that CI can save it
# and then run them with --offline: the Leshan connector and the Android BLE gateway as
# their parts of the checks build them, and what the end-to-end test asks of the connector.
# It runs the same Maven commands, because some plugins fetch what they need only as
# they run, which `dependency:go-offline` misses. No test runs: no test has the tag that
# is asked for.
#
#   scripts/prefetch-maven.sh
#
# MAVEN_ARGS reaches every command, such as -Dmaven.repo.local=<dir> for another repository.
# It needs the JDK connectors/lwm2m-leshan/.java-version names, and leaves no target/ behind.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mvn=(./mvnw --batch-mode --no-transfer-progress)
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
