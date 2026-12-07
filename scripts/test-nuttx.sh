#!/usr/bin/env bash
# The agent on NuttX's simulator (IOF-152, IOF-153, IOF-154; design/posix/v1.2.md): builds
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
# The NuttX release the tests run on, for NuttX and its apps both, and the kconfiglib its
# CMake build needs. Raising either is a change to this script.
nuttx_tag=nuttx-13.1.1
kconfiglib=14.1.0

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
git clone --quiet --depth 1 --branch "$nuttx_tag" -c advice.detachedHead=false \
  https://github.com/apache/nuttx.git "$work/nuttx"
git clone --quiet --depth 1 --branch "$nuttx_tag" -c advice.detachedHead=false \
  https://github.com/apache/nuttx-apps.git "$work/apps"
# kconfiglib is pure Python, so any pip installs it for the python3 CMake runs.
if python3 -m pip --version >/dev/null 2>&1; then pip=(python3 -m pip); else pip=(pip3); fi
"${pip[@]}" install --quiet --target "$work/py" "kconfiglib==$kconfiglib"
export PYTHONPATH="$work/py" PATH="$work/py/bin:$PATH"

# The agent's directory joins the apps tree as an external application.
mkdir "$work/apps/external"
printf 'nuttx_add_subdirectory()\nnuttx_generate_kconfig(MENUDESC "External")\n' \
  >"$work/apps/external/CMakeLists.txt"
ln -s "$repo/agent/ports/nuttx" "$work/apps/external/iof"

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

cmake -S "$work/nuttx" -B "$work/build" -GNinja -DBOARD_CONFIG=sim:iof \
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
