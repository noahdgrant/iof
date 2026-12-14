#!/usr/bin/env bash
# Tests scripts/check-platform-folders.py: in a repository with two platforms and a shared
# folder, a build file or an #include that names the other platform's folder fails, naming the
# line, from a port, a sample, the shared folder and the core; the platform's own folders, the
# shared one and a comment do not.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
mkdir -p "$work/scripts/checks/core"
cp scripts/changed-parts.sh scripts/retry.sh "$work/scripts/"
cp scripts/checks/lib.sh "$work/scripts/checks/"
: >"$work/scripts/checks/shared-paths.txt"
echo 'The core' >"$work/scripts/checks/core/description"
echo 1 >"$work/scripts/checks/core/order"
echo 'Run it.' >"$work/scripts/checks/core/how-to-run.md"
echo '^agent/ports/both/' >"$work/scripts/checks/core/paths"
git -C "$work" init -q

# file <path> <content>
file() { mkdir -p "$(dirname "$work/$1")"; printf '%s\n' "$2" >"$work/$1"; }
# check <case> <want exit code> <text the output must contain>
check() {
  local out code=0
  out="$(python3 "$here/scripts/check-platform-folders.py" "$work" 2>&1)" || code=$?
  if [ "$code" != "$2" ] || [[ "$out" != *"$3"* ]]; then
    printf 'FAIL %s: exit %s (want %s, with "%s"), output:\n%s\n' "$1" "$code" "$2" "$3" "$out"
    failures=$((failures + 1))
  fi
}
# refuses <case> <path> <content> <folder>: that file fails, and the check passes without it.
refuses() {
  file "$2" "$3"
  check "$1" 1 "$2:1: "
  check "$1, the folder" 1 "builds on $4"
  rm "$work/$2"
}

file agent/ports/both/CMakeLists.txt 'add_library(both src/both.c)'
file agent/ports/one/CMakeLists.txt $'# As ../two/CMakeLists.txt does.\ninclude_directories(../both/include ${agent}/ports/one/include)'
file agent/ports/two/src/two.c $'// ports/one/ does the same.\n#include "two.h"'
file samples/one/app/CMakeLists.txt 'set(sources ${root}/agent/ports/one/src/one.c ${root}/agent/ports/both/src/both.c)'
file samples/two/app/README.md 'See samples/one/app and agent/ports/one/.'
check "own and shared folders" 0 "(both are shared)"
refuses "a port" agent/ports/two/CMakeLists.txt 'add_library(two ../one/src/one.c)' agent/ports/one/
refuses "a port by its path" agent/ports/two/kernel.cmake 'include(${agent}/ports/one/kernel.cmake)' agent/ports/one/
refuses "a source" agent/ports/two/src/x.c '#include "../../one/src/one.h"' agent/ports/one/
refuses "a sample" samples/two/app/CMakeLists.txt 'set(s ${root}/agent/ports/one/src/one.c)' agent/ports/one/
refuses "a sample of a sample" samples/two/app/CMakeLists.txt 'include(${root}/samples/one/app/pin.cmake)' samples/one/
refuses "the shared folder" agent/ports/both/x.cmake 'include(${CMAKE_CURRENT_LIST_DIR}/../one/pin.cmake)' agent/ports/one/
refuses "the core" agent/core/CMakeLists.txt 'include_directories(../ports/one/include)' agent/ports/one/
check "nothing left" 0 ""
echo '^nothing/' >"$work/scripts/checks/core/paths"
check "no shared folder" 2 "the core part reads no folder"

if [ "$failures" -ne 0 ]; then
  echo "test-check-platform-folders: $failures case(s) failed" >&2
  exit 1
fi
echo "check-platform-folders: every case passes"
