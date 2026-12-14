#!/usr/bin/env bash
# Runs Maven with the wrapper in the current directory, downloading from the first place in
# scripts/maven-sources.txt, and runs the same command again with the next place when it
# fails, so that one place that throttles or lacks a file does not fail it.
#
#   scripts/maven-from-sources.sh [--record | --fetched] <Maven argument>...
#
# Every artifact, plugins and POMs included, must have the SHA-256 that
# connectors/lwm2m-leshan/.mvn/checksums/checksums.sha256 gives it, whichever place it came
# from. One with no checksum there fails the command; one with another checksum is deleted
# from Maven's repository, so that the next place is asked for it. --record adds the
# checksum of what is missing there instead (scripts/prefetch-maven.sh --record makes the
# file anew).
#
# --fetched downloads nothing: it runs the command once, with what Maven's repository holds
# already, and any file that is missing or has another checksum fails it. It is for a command
# that holds a secret or must not run twice, such as a publish. It blocks every place instead
# of giving Maven --offline, with which Maven skips a goal that uploads and still succeeds.
#
# While another place is left to ask, Maven tries a request only twice more, and gives up on
# a place whose Retry-After asks for more than five seconds. The last place gets the tries
# connectors/lwm2m-leshan/.mvn/maven.config sets. With IOF_MAVEN_WORKED, a file's path, the
# place that worked is written there, and the next command that has it asks that one first.
#
# Maven's repository is the one MAVEN_ARGS sets with -Dmaven.repo.local, or else
# ~/.m2/repository. For a test, IOF_MAVEN_SOURCES, a list of URLs separated by spaces,
# replaces the places, IOF_MAVEN_CHECKSUMS the directory that holds checksums.sha256, and
# IOF_MVNW the wrapper. Exits 0, or as the last place's Maven did.
set -uo pipefail
scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
checksums="${IOF_MAVEN_CHECKSUMS:-$scripts/../connectors/lwm2m-leshan/.mvn/checksums}"
checksums="$(realpath -m "$checksums")"
unknown=-Daether.artifactResolver.postProcessor.trustedChecksums.failIfMissing=true
fetched=""
case "${1:-}" in
--record)
  unknown=-Daether.artifactResolver.postProcessor.trustedChecksums.record=true
  shift
  ;;
--fetched)
  fetched=1
  shift
  ;;
esac
read -ra sources <<<"${IOF_MAVEN_SOURCES:-$(grep -v '^#' "$scripts/maven-sources.txt" | tr '\n' ' ')}"
repository="$HOME/.m2/repository"
if [[ " ${MAVEN_ARGS:-} " =~ \ -Dmaven\.repo\.local=([^ ]+) ]]; then
  repository="${BASH_REMATCH[1]}"
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Deletes what is in Maven's repository with another checksum than the recorded one, such as
# a file a place served wrong. Maven would otherwise use it again, and fail again.
delete_wrong() {
  [ -s "$checksums/checksums.sha256" ] && [ -d "$repository" ] || return 0
  (
    cd "$repository" || exit
    sha256sum --check --ignore-missing --quiet "$checksums/checksums.sha256" 2>/dev/null |
      sed -n 's/: FAILED$//p' | while IFS= read -r file; do
      echo "maven-from-sources: deleting $file, whose checksum is not the recorded one" >&2
      rm -f "$file"
    done
  )
}

# run <settings' mirrors> <Maven argument>...: Maven with those mirrors and every check, once.
run() {
  echo "<settings><mirrors>$1</mirrors></settings>" >"$work/settings.xml"
  shift
  "${IOF_MVNW:-./mvnw}" --batch-mode --no-transfer-progress --global-settings "$work/settings.xml" \
    -Dmaven.repo.local="$repository" \
    -Daether.trustedChecksumsSource.summaryFile=true \
    -Daether.trustedChecksumsSource.summaryFile.basedir="$checksums" \
    -Daether.trustedChecksumsSource.summaryFile.originAware=false \
    -Daether.artifactResolver.postProcessor.trustedChecksums=true \
    -Daether.artifactResolver.postProcessor.trustedChecksums.checksumAlgorithms=SHA-256 \
    "$unknown" "$@"
}

if [ -n "$fetched" ]; then
  code=0
  run '<mirror><id>central</id><mirrorOf>*</mirrorOf><url>http://0.0.0.0/</url><blocked>true</blocked></mirror>' \
    "$@" || code=$?
  # Maven reports some files that are missing as an internal error, a NullPointerException.
  [ "$code" = 0 ] || echo "maven-from-sources: Maven failed (exit $code) with only what was fetched before. If a file is missing, run what downloads it first, such as scripts/prefetch-maven.sh: $*" >&2
  exit "$code"
fi

# The place that worked for the command before, first.
if [ -n "${IOF_MAVEN_WORKED:-}" ] && [ -s "$IOF_MAVEN_WORKED" ]; then
  worked="$(cat "$IOF_MAVEN_WORKED")"
  ordered=("$worked")
  for source in "${sources[@]}"; do
    [ "$source" = "$worked" ] || ordered+=("$source")
  done
  sources=("${ordered[@]}")
fi

code=1
for ((i = 0; i < ${#sources[@]}; i++)); do
  source="${sources[i]}" patience=()
  if ((i + 1 < ${#sources[@]})); then
    patience=(-Daether.connector.http.retryHandler.count=2 -Daether.connector.http.retryHandler.intervalMax=5000)
  fi
  delete_wrong
  # As Maven's own settings, under the ID `central`: Maven notes the ID an artifact came
  # from, and later builds look for those of `central`. The second mirror is the one Maven's
  # own settings have, which blocks plain HTTP from any other computer.
  code=0
  run "<mirror><id>central</id><mirrorOf>central</mirrorOf><url>$source</url></mirror>
    <mirror><id>maven-default-http-blocker</id><mirrorOf>external:http:*</mirrorOf><url>http://0.0.0.0/</url><blocked>true</blocked></mirror>" \
    "${patience[@]}" "$@" || code=$?
  if [ "$code" = 0 ]; then
    [ -z "${IOF_MAVEN_WORKED:-}" ] || echo "$source" >"$IOF_MAVEN_WORKED"
    exit 0
  fi
  echo "maven-from-sources: Maven failed (exit $code) with $source: $*" >&2
done
echo "maven-from-sources: no place was left to try. If a version changed, run scripts/prefetch-maven.sh --record and commit the checksums" >&2
exit "$code"
