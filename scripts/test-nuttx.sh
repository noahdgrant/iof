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
  echo "NuttX tests not run: missing:$missing"
  exit 0
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The agent's directory joins the apps tree as an external application.
nuttx_fetch "$work" "$repo/agent/ports/nuttx"

# The simulator's own nsh configuration, without its init script (which needs genromfs)
# and with the tests' runner as the first program, which powers the simulator off.
config="$work/nuttx/boards/sim/sim/sim/configs/iof"
mkdir "$config"
{
  grep -v '^CONFIG_ETC_ROMFS\|^CONFIG_SYSTEM_NXINIT\|^CONFIG_INIT_ENTRYPOINT' \
    "$work/nuttx/boards/sim/sim/sim/configs/nsh/defconfig"
  printf '%s\n' 'CONFIG_INIT_ENTRYPOINT="iof_nuttx_tests_main"' CONFIG_IOF_TESTS=y \
    CONFIG_CRYPTO_MBEDTLS=y CONFIG_FS_TMPFS=y
} >"$config/defconfig"

# NuttX's configure downloads mbedTLS, so it is tried again as nuttx_disco_build's is.
retry cmake -S "$work/nuttx" -B "$work/build" -GNinja -DBOARD_CONFIG=sim:iof \
  -DNUTTX_APPS_DIR="$work/apps" >"$work/configure.log" 2>&1 ||
  { cat "$work/configure.log" >&2; exit 1; }
ninja -C "$work/build" >"$work/build.log" 2>&1 || { tail -50 "$work/build.log" >&2; exit 1; }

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
