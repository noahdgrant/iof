#!/usr/bin/env bash
# Tests how the checks find what they need with no variable set (scripts/checks/lib.sh):
# use_jdk, the JDK of the release a .java-version pins, use_zephyr_workspace, the Zephyr
# workspace scripts/zephyr-workspace.sh makes when given no folder, and use_zephyr_sdk, the
# Zephyr SDK. Each runs against fake JDKs, workspaces and SDKs in a scratch folder, so it
# needs no Java and no Zephyr.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
lib="$PWD/scripts/checks/lib.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
fail() {
  echo "FAIL $1"
  failures=$((failures + 1))
}

# expect <case> <want exit code> <want output> <bash code>: runs the code in a fresh bash that
# has sourced scripts/checks/lib.sh, from the scratch folder, and compares its exit code and
# everything it printed.
expect() {
  local name=$1 want=$2 text=$3 out code=0
  out="$(cd "$work" && bash -c ". \"\$1\"; $4" bash "$lib" 2>&1)" || code=$?
  if [ "$code" != "$want" ] || [ "$out" != "$text" ]; then
    fail "$name: exit $code (want $want), output:
$out
wanted:
$text"
  fi
}

# fake_jdk <folder> <release> [java]: a JDK that says it is that release, in its release
# file, or with java only through what its java prints.
fake_jdk() {
  mkdir -p "$1/bin"
  printf '#!/bin/sh\necho "Property settings:" >&2\necho "    java.version = %s" >&2\n' "$2" >"$1/bin/java"
  printf '#!/bin/sh\n' >"$1/bin/javac"
  chmod +x "$1/bin/java" "$1/bin/javac"
  [ "${3:-}" = java ] || printf 'IMPLEMENTOR="Some vendor"\nJAVA_VERSION="%s"\n' "$2" >"$1/release"
}

# The release the fake project pins, which no real JDK on this machine is.
mkdir -p "$work/project"
echo "77.0.3+9" >"$work/project/.java-version"
jdks="$work/jdks"
fake_jdk "$jdks/a-old" 77.0.2
fake_jdk "$jdks/b-match" 77.0.3
fake_jdk "$jdks/c-also" 77.0.3.1
fake_jdk "$work/home/only-java" 77.0.3 java
fake_jdk "$work/other" 76.0.1
# A JRE: java alone, with no compiler.
mkdir -p "$work/jre/jre-77/bin"
cp "$jdks/b-match/bin/java" "$work/jre/jre-77/bin/java"
printf 'JAVA_VERSION="77.0.3"\n' >"$work/jre/jre-77/release"
# A PATH that holds the usual tools and no java.
mkdir -p "$work/tools"
for tool in sed cat sort tail dirname; do ln -s "$(command -v "$tool")" "$work/tools/$tool"; done
# run_jdk <JAVA_HOME or empty> <search> <code>: the code with that JAVA_HOME, the search and
# the PATH above.
run_jdk() {
  printf 'export PATH=%q IOF_JDK_SEARCH=%q; %s %s' "$work/tools" "$2" \
    "$( [ -n "$1" ] && printf 'export JAVA_HOME=%q;' "$1" || printf 'unset JAVA_HOME;')" "$3"
}
report='use_jdk project; echo "JAVA_HOME=${JAVA_HOME:-}"; echo "PATH=${PATH%%:*}"'

expect "a JAVA_HOME of the release wins" 0 "project: JDK 77.0.3.1, from JAVA_HOME ($jdks/c-also)
JAVA_HOME=$jdks/c-also
PATH=$jdks/c-also/bin" "$(run_jdk "$jdks/c-also" "$jdks/*" "$report")"

expect "another release in JAVA_HOME gives way to one found" 0 "project: JAVA_HOME ($work/other) is JDK 76.0.1, but .java-version pins 77.0.3; looking for one
project: JDK 77.0.3, found at $jdks/b-match
JAVA_HOME=$jdks/b-match
PATH=$jdks/b-match/bin" "$(run_jdk "$work/other" "$jdks/*" "$report")"

expect "with no JAVA_HOME, the first JDK of the release in the search, in its order" 0 "project: JDK 77.0.3.1, found at $jdks/c-also
JAVA_HOME=$jdks/c-also
PATH=$jdks/c-also/bin" "$(run_jdk "" "$work/nowhere/*:$jdks/c-*:$jdks/*" "$report")"

expect "a JDK with no release file, by what its java says" 0 "project: JDK 77.0.3, found at $work/home/only-java
JAVA_HOME=$work/home/only-java
PATH=$work/home/only-java/bin" "$(run_jdk "" "$work/home/*" "$report")"

mkdir -p "$work/path-java"
ln -s "$jdks/b-match/bin/java" "$work/path-java/java"
expect "with no JAVA_HOME, a java of the release on PATH" 0 "project: JDK 77.0.3, from PATH ($work/path-java/java)
JAVA_HOME=
PATH=$work/path-java" \
  "$(run_jdk "" "$work/nowhere/*" "export PATH=$work/path-java:\$PATH; $report")"

expect "a JRE, or a JDK of another release, is not taken" 1 \
  "project: no JDK 77.0.3, the release .java-version pins, in JAVA_HOME, on PATH or in $work/jre/* $jdks/a-* $work/other; install one there, from any vendor, or set JAVA_HOME to one" \
  "$(run_jdk "" "$work/jre/*:$jdks/a-*:$work/other" "use_jdk project")"

# The search covers where JDKs are usually installed.
for place in "/usr/lib/jvm/*" "/usr/java/*" "/opt/*jdk*" "/home/u/.sdkman/candidates/java/*" \
  "/home/u/.local/share/mise/installs/java/*" "/home/u/.asdf/installs/java/*" "/home/u/.jdks/*" \
  "/Library/Java/JavaVirtualMachines/*/Contents/Home"; do
  search="$(HOME=/home/u bash -c '. "$1"; jdk_search_default' bash "$lib")"
  [[ ":$search:" == *":$place:"* ]] || fail "the JDK search has no $place: $search"
done

# The Zephyr workspace scripts/zephyr-workspace.sh makes when given no folder.
version="$(bash -c '. "$1"; zephyr_version' bash "$lib")"
# fake_workspace <folder> [venv]: a west workspace there, with a Python environment or not.
fake_workspace() {
  mkdir -p "$1/.west" "$1/zephyr"
  echo "VERSION_MAJOR = 4" >"$1/zephyr/VERSION"
  if [ "${2:-}" = venv ]; then
    mkdir -p "$1/.venv/bin"
    printf '#!/bin/sh\n' >"$1/.venv/bin/python"
    chmod +x "$1/.venv/bin/python"
  fi
}
ws_report='use_zephyr_workspace; echo "status=$? ZEPHYR_BASE=${ZEPHYR_BASE:-} VIRTUAL_ENV=${VIRTUAL_ENV:-} PATH=${PATH%%:*}"'
data="$work/data"
fake_workspace "$data/iof/zephyr-$version" venv
expect "with no ZEPHYR_BASE, the workspace in XDG_DATA_HOME and its Python environment" 0 \
  "Zephyr workspace: $data/iof/zephyr-$version
status=0 ZEPHYR_BASE=$data/iof/zephyr-$version/zephyr VIRTUAL_ENV=$data/iof/zephyr-$version/.venv PATH=$data/iof/zephyr-$version/.venv/bin" \
  "unset ZEPHYR_BASE VIRTUAL_ENV; export XDG_DATA_HOME=$data PATH=/usr/bin; $ws_report"

fake_workspace "$work/home/.local/share/iof/zephyr-$version"
expect "with no XDG_DATA_HOME, the workspace under HOME, without a Python environment" 0 \
  "Zephyr workspace: $work/home/.local/share/iof/zephyr-$version
status=0 ZEPHYR_BASE=$work/home/.local/share/iof/zephyr-$version/zephyr VIRTUAL_ENV= PATH=/usr/bin" \
  "unset ZEPHYR_BASE VIRTUAL_ENV XDG_DATA_HOME; export HOME=$work/home PATH=/usr/bin; $ws_report"

expect "a ZEPHYR_BASE that is set wins" 0 "status=0 ZEPHYR_BASE=/elsewhere/zephyr VIRTUAL_ENV= PATH=/usr/bin" \
  "unset VIRTUAL_ENV; export ZEPHYR_BASE=/elsewhere/zephyr XDG_DATA_HOME=$data PATH=/usr/bin; $ws_report"

fake_workspace "$work/old/iof/zephyr-0.0.1" venv
mkdir -p "$work/half/iof/zephyr-$version/zephyr"
for pair in "no workspace|$work/none" "only another release's|$work/old" "a folder that is no workspace|$work/half"; do
  expect "with ${pair%%|*}, none is used" 0 "status=1 ZEPHYR_BASE= VIRTUAL_ENV= PATH=/usr/bin" \
    "unset ZEPHYR_BASE VIRTUAL_ENV; export XDG_DATA_HOME=${pair#*|} PATH=/usr/bin; $ws_report"
done
expect "the hint names the workspace's folder and how to make it" 0 \
  "ZEPHYR_BASE is not set and there is no Zephyr workspace at $work/none/iof/zephyr-$version: make one with scripts/zephyr-workspace.sh, or set ZEPHYR_BASE to the zephyr folder of a Zephyr $version workspace" \
  "export XDG_DATA_HOME=$work/none; zephyr_workspace_hint"

# The Zephyr SDK: the release Zephyr names, else the latest.
sdks="$work/sdks"
for release in 0.16.8 0.17.0 0.17.4 0.9.1; do
  mkdir -p "$sdks/zephyr-sdk-$release"
  echo "$release" >"$sdks/zephyr-sdk-$release/sdk_version"
done
mkdir -p "$sdks/zephyr-sdk-broken" "$work/zephyr"
sdk_report='use_zephyr_sdk; echo "ZEPHYR_SDK_INSTALL_DIR=${ZEPHYR_SDK_INSTALL_DIR:-}"'
sdk_env="unset ZEPHYR_SDK_INSTALL_DIR; export ZEPHYR_BASE=$work/zephyr IOF_ZEPHYR_SDK_SEARCH=$sdks/*"
echo 0.17.0 >"$work/zephyr/SDK_VERSION"
expect "the SDK of the release Zephyr names" 0 "Zephyr SDK: 0.17.0, found at $sdks/zephyr-sdk-0.17.0 (Zephyr names 0.17.0)
ZEPHYR_SDK_INSTALL_DIR=$sdks/zephyr-sdk-0.17.0" "$sdk_env; $sdk_report"
echo 0.18.0 >"$work/zephyr/SDK_VERSION"
expect "without it, the latest SDK" 0 "Zephyr SDK: 0.17.4, found at $sdks/zephyr-sdk-0.17.4 (Zephyr names 0.18.0)
ZEPHYR_SDK_INSTALL_DIR=$sdks/zephyr-sdk-0.17.4" "$sdk_env; $sdk_report"
expect "a ZEPHYR_SDK_INSTALL_DIR that is set wins" 0 "ZEPHYR_SDK_INSTALL_DIR=/elsewhere/sdk" \
  "$sdk_env; export ZEPHYR_SDK_INSTALL_DIR=/elsewhere/sdk; $sdk_report"
expect "with no SDK, nothing is set" 0 "ZEPHYR_SDK_INSTALL_DIR=" \
  "$sdk_env; export IOF_ZEPHYR_SDK_SEARCH=$work/none/*; $sdk_report"
mkdir -p "$work/home/.cmake/packages/Zephyr-sdk"
echo "$sdks/zephyr-sdk-0.9.1/cmake" >"$work/home/.cmake/packages/Zephyr-sdk/abc123"
search="$(HOME=$work/home bash -c '. "$1"; zephyr_sdk_search_default' bash "$lib")"
[[ "$search" == "$sdks/zephyr-sdk-0.9.1:$work/home/zephyr-sdk-*:"* ]] ||
  fail "the SDK search does not start with the SDK CMake's registry names: $search"

if [ "$failures" -gt 0 ]; then
  echo "test-check-tools: $failures failed" >&2
  exit 1
fi
echo "check tools: use_jdk finds the pinned JDK, use_zephyr_workspace the default workspace, use_zephyr_sdk the SDK"
