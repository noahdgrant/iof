#!/usr/bin/env bash
# Tests scripts/publish-maven.sh, which publishes the Leshan connector to Maven Central in
# the release workflow. A stand-in gpg and Maven record each call instead of signing and
# uploading, and a directory stands in for Maven Central. scripts/test-publish-maven-run.sh
# runs it with the real ones.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir -p "$work/bin"
cat >"$work/bin/gpg" <<'EOF2'
#!/usr/bin/env bash
echo "gpg $* key=$(cat)" >>"$CALLS"
EOF2
cat >"$work/bin/mvn" <<'EOF2'
#!/usr/bin/env bash
args=("$@")
for i in "${!args[@]}"; do
  [ "${args[$i]}" != --settings ] || args[$((i + 1))]=settings.xml
done
echo "$(basename "$PWD") mvn ${args[*]}" >>"$CALLS"
EOF2
chmod +x "$work/bin/gpg" "$work/bin/mvn"

# repository <version>...: a repository that holds the connector at each version given.
repository() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo"
  local version directory
  for version in "$@"; do
    directory="$work/repo/io/github/noahdgrant/iof-connector-leshan/$version"
    mkdir -p "$directory"
    : >"$directory/iof-connector-leshan-$version.pom"
  done
}

all='gpg --batch --quiet --import key=KEY
lwm2m-leshan mvn --settings settings.xml -P release -Dmaven.install.skip=true -Dmaven.test.skip=true deploy'

# expect "<case>" "<exit>" "<calls>" "<text the output must hold, or empty>" <version> NAME=value...
expect() {
  local case="$1" want_exit="$2" want="$3" text="$4" version="$5" exit=0
  shift 5
  : >"$work/calls"
  env -i PATH="$work/bin:$PATH" CALLS="$work/calls" IOF_MAVEN="$work/bin/mvn" \
    IOF_MAVEN_REPOSITORY="file://$work/repo" "$@" \
    scripts/publish-maven.sh "$version" >"$work/out" 2>&1 || exit=$?
  if [ "$exit" != "$want_exit" ] || [ "$(cat "$work/calls")" != "$want" ]; then
    printf 'publish-maven: %s: expected exit %s and calls\n%s\ngot exit %s and calls\n%s\noutput:\n%s\n' \
      "$case" "$want_exit" "$want" "$exit" "$(cat "$work/calls")" "$(cat "$work/out")" >&2
    status=1
  elif [ -n "$text" ] && ! grep -qF -- "$text" "$work/out"; then
    printf 'publish-maven: %s: output lacks %s:\n%s\n' "$case" "$text" "$(cat "$work/out")" >&2
    status=1
  fi
}

secrets=(MAVEN_CENTRAL_USERNAME=u MAVEN_CENTRAL_PASSWORD=p MAVEN_GPG_PRIVATE_KEY=KEY MAVEN_GPG_PASSPHRASE=x)

repository
expect "with no secrets it publishes nothing, says so, and passes" 0 "" \
  "::notice title=Maven Central::MAVEN_CENTRAL_USERNAME is not set" 0.2.0
for missing in 0 1 2 3; do
  rest=("${secrets[@]}")
  rest[missing]="${rest[missing]%%=*}="
  expect "an empty ${rest[missing]%=} is no secret" 0 "" "::notice" 0.2.0 "${rest[@]}"
done
expect "with every secret it signs and deploys with the release profile" 0 "$all" "" 0.2.0 "${secrets[@]}"
repository 0.1.0
expect "it skips a version Maven Central has, as when a run is repeated" 0 "" \
  "iof-connector-leshan 0.1.0 is on Maven Central already" 0.1.0 "${secrets[@]}"
expect "another version is published" 0 "$all" "" 0.2.0 "${secrets[@]}"
expect "with no version it publishes nothing" 2 "" "" "" "${secrets[@]}"

# What downloads for it runs without its secrets.
for secret in "${secrets[@]}"; do
  code=0
  out="$(env "$secret" scripts/prefetch-maven.sh --release 2>&1)" || code=$?
  if [ "$code" != 2 ] || ! grep -qF "${secret%%=*} is set" <<<"$out"; then
    printf 'publish-maven: prefetch-maven.sh with %s: exit %s, want 2\n%s\n' "${secret%%=*}" "$code" "$out" >&2
    status=1
  fi
done

[ "$status" = 0 ] && echo "publish maven: the connector once, signed, and nothing without its secrets"
exit "$status"
