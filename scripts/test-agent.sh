#!/usr/bin/env bash
# Builds and runs on Linux the tests of the folders of agent/ it is given, and of no other: a
# platform's part of the checks gives its own, and the core part the core and the layers no
# platform owns. What a folder builds on is built too, and its tests are not
# (iof_builds_on in agent/CMakeLists.txt).
#
#   scripts/test-agent.sh <folder of agent/>...    such as: core ports/threadx
#
# Needs cmake, make, a C compiler, OpenSSL 3's headers and the network, for zcbor and what the
# folder's CMakeLists.txt downloads. Fails when a folder has no test.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -ge 1 ] || { echo "usage: scripts/test-agent.sh <folder of agent/>..." >&2; exit 2; }
ports=()
for folder; do
  [ -f "agent/$folder/CMakeLists.txt" ] || { echo "test-agent: no agent/$folder/CMakeLists.txt" >&2; exit 2; }
  [ "$folder" = "${folder#ports/}" ] || ports+=("${folder#ports/}")
done
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT
# Never an empty list, which is every port: the test platform builds on ports/posix anyway.
[ ${#ports[@]} -gt 0 ] || ports=(posix)
cmake -G "Unix Makefiles" -S agent -B "$build" -DCMAKE_BUILD_TYPE=Debug \
  -DIOF_PORTS="$(IFS=';'; echo "${ports[*]}")"
for folder; do
  make -C "$build/$folder" -j"$(nproc)"
  echo "The tests of agent/$folder:"
  ctest --test-dir "$build/$folder" --output-on-failure --no-tests=error
done
