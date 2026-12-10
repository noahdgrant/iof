#!/usr/bin/env bash
# Installs the Maven a connector's stock Maven wrapper pins, trying the download again
# when it fails on the network, so one dropped download from Maven Central does not fail
# the checks. connectors/lwm2m-leshan/mvnw stays the stock script, so it can be regenerated.
#
#   scripts/fetch-maven.sh <dir>    <dir> holds mvnw and .mvn/wrapper/maven-wrapper.properties
#
# The wrapper downloads Maven once, checks its checksum and installs it under
# MAVEN_USER_HOME (~/.m2 when unset); with Maven installed, it downloads nothing. It runs
# with MVNW_VERBOSE=true, so wget or curl say why a download failed. Only the wrapper's
# "Failed to fetch" is tried again, and not when the server answered 4xx other than 408
# or 429, such as a 404 for a wrong URL: that, a checksum mismatch or any other failure
# fails at once. IOF_MAVEN_TRIES (3) sets how many times it tries, and
# IOF_MAVEN_RETRY_WAIT the seconds before the second try (10), doubled before each after.
# Exits 0 once Maven runs, and otherwise as the wrapper's last try did.
set -euo pipefail
dir="${1:?usage: scripts/fetch-maven.sh <dir holding mvnw>}"
tries="${IOF_MAVEN_TRIES:-3}"
wait="${IOF_MAVEN_RETRY_WAIT:-10}"
err="$(mktemp)"
trap 'rm -f "$err"' EXIT
cd "$dir"
for ((try = 1; ; try++)); do
  code=0
  MVNW_VERBOSE=true ./mvnw --version 2>"$err" || code=$?
  cat "$err" >&2
  [ "$code" != 0 ] || exit 0
  fetch="$(grep -E '^(wget|curl): Failed to fetch ' "$err" || true)"
  [ -n "$fetch" ] || exit "$code"
  # wget says "ERROR 404: Not Found.", curl -f "The requested URL returned error: 404".
  status="$(grep -oE '(ERROR|returned error:) [0-9]{3}' "$err" | tail -n 1 | grep -oE '[0-9]{3}$' || true)"
  case "$status" in
  408 | 429) ;;
  4??)
    echo "scripts/fetch-maven.sh: not trying again: the server answered $status: $fetch" >&2
    exit "$code"
    ;;
  esac
  if [ "$try" -ge "$tries" ]; then
    echo "scripts/fetch-maven.sh: gave up after $tries tries: $fetch" >&2
    exit "$code"
  fi
  echo "scripts/fetch-maven.sh: try $try of $tries failed ($fetch); trying again in ${wait}s" >&2
  sleep "$wait"
  wait=$((wait * 2))
done
