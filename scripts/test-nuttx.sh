#!/usr/bin/env bash
# The agent on NuttX's simulator (IOF-152, IOF-153, IOF-154; design/posix.md): builds
# NuttX with the agent core, the POSIX platform layer and mbedTLS from agent/ports/nuttx,
# runs its tests in the simulator, and fails unless each prints that it passed.
#
#   scripts/test-nuttx.sh
#
# It needs git, cmake, ninja, gcc, python3 with pip (or pip3), and the network, for NuttX, its apps,
# mbedTLS and zcbor. Where one is missing it says so and exits 0, but in CI it fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
repo="$PWD"
# The NuttX release the tests run on, and how it is fetched.
# shellcheck source=scripts/nuttx-lib.sh
. scripts/nuttx-lib.sh

missing=""
for tool in git cmake ninja gcc python3; do
  command -v "$tool" >/dev/null || missing="$missing $tool"
done
if [ -n "$missing" ]; then
  if [ -n "${CI:-}" ]; then
    echo "scripts/test-nuttx.sh: missing:$missing" >&2
    exit 1
  fi
  pass_not_kept "NuttX tests not run: missing:$missing"
  exit 0
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The agent's directory joins the apps tree as an external application.
nuttx_fetch "$work" "$repo/agent/ports/nuttx"

# The tests' runner is the first program, and it powers the simulator off.
nuttx_sim_build "$work" 'CONFIG_INIT_ENTRYPOINT="iof_nuttx_tests_main"' CONFIG_IOF_TESTS=y

# NuttX's console ends lines with CR LF.
timeout 300 "$work/build/nuttx" 2>&1 | tr -d '\r' >"$work/run.log" || true
cat "$work/run.log"
for test in iof_verify_test iof_restart_test iof_mqtt_test; do
  grep -qx "$test: PASS" "$work/run.log" || {
    echo "scripts/test-nuttx.sh: $test did not pass on NuttX's simulator" >&2
    exit 1
  }
done
grep -qx 'iof tests: ALL PASSED' "$work/run.log" || {
  echo "scripts/test-nuttx.sh: the tests did not all pass" >&2
  exit 1
}
