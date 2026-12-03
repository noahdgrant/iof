#!/usr/bin/env bash
# Prints the agent's flash and RAM use as a Markdown section for the release notes
# (IOF-100). It builds the application in tests/footprint for an emulated Cortex-M board
# without the agent, then with it at two example slot sizes, and reports each
# difference, with the target, Zephyr version, compiler and configuration it measured.
# The slot size sets no code: it sets the flash the two slots take in the storage
# partition, which the script works out from the slot and piece sizes, as the store
# lays them out (agent/core/src/store.h).
# Each build sets the receive buffer to the slot size, as the larger of the two would
# go unused. Needs a Zephyr 4.3 workspace: ZEPHYR_BASE names its zephyr folder, and the
# Zephyr SDK and the workspace's Python packages are installed.
#
# Usage: scripts/footprint.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ $# -ne 0 ] || [ -z "${ZEPHYR_BASE:-}" ]; then
  echo "usage: ZEPHYR_BASE=<zephyr folder of a Zephyr 4.3 workspace> scripts/footprint.sh" >&2
  exit 2
fi
app=tests/footprint
board=mps2/an385
# Examples to show how the figures move, not defaults (IOF-51, IOF-52).
slot_sizes=(1024 4096)
piece="$(sed -n 's/^CONFIG_IOF_SET_PIECE_SIZE=\([0-9]*\)$/\1/p' "$app/iof.conf")"
# Each stored record adds 13 bytes to its piece of the set (agent/core/src/store.h).
record_overhead=13
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT

# build <name> [<cmake args>...]: builds the application into $out/<name>, logging to
# $out/<name>.log, and sets flash and ram to the bytes the linker placed in each.
build() {
  local name=$1
  shift
  if ! { cmake -GNinja -S "$app" -B "$out/$name" -DBOARD="$board" "$@" &&
    cmake --build "$out/$name"; } >"$out/$name.log" 2>&1; then
    cat "$out/$name.log" >&2
    echo "footprint: the $name build failed" >&2
    exit 1
  fi
  flash="$(sed -n 's/^ *FLASH: *\([0-9]*\) B .*/\1/p' "$out/$name.log")"
  ram="$(sed -n 's/^ *RAM: *\([0-9]*\) B .*/\1/p' "$out/$name.log")"
  if ! [[ "$flash" =~ ^[0-9]+$ && "$ram" =~ ^[0-9]+$ ]]; then
    echo "footprint: the $name build reported no flash and RAM use (see $out/$name.log)" >&2
    exit 1
  fi
}

build without
flash_without=$flash ram_without=$ram
rows=""
for slot in "${slot_sizes[@]}"; do
  build "slot_$slot" -DEXTRA_CONF_FILE=iof.conf \
    -DCONFIG_IOF_SET_SLOT_SIZE="$slot" -DCONFIG_IOF_RECEIVE_BUFFER_SIZE="$slot"
  storage=$((2 * (slot + (slot + piece - 1) / piece * record_overhead)))
  rows+="| $slot bytes | $((flash - flash_without)) bytes | $((ram - ram_without)) bytes | $storage bytes |"$'\n'
done

zephyr="$(sed -n 's/^-- Zephyr version: \([^ ]*\) .*/\1/p' "$out/without.log" | head -n 1)"
cc="$(sed -n 's/^CMAKE_C_COMPILER:[A-Z]*=//p' "$out/without/CMakeCache.txt")"
compiler="$("$cc" --version | head -n 1)"
cat <<TABLE
## Agent flash and RAM

What the agent adds to a firmware: the application in \`tests/footprint\` built with the
agent and without it, and the difference. The agent here is the core and the Zephyr
platform layer, without a transport. The slot sizes are examples to show how the figures
move, not defaults: the firmware developer sets them. Each build sets the receive buffer
to the slot size. Flash and RAM are what the build adds. Flag set storage is flash in the
storage partition, besides: two slots, each held in pieces of $piece bytes with
$record_overhead bytes of record per piece, so 2 × (slot size + pieces × $record_overhead).
The partition, which the firmware developer sizes, also holds the commit record, a
record per flag and the counters, and the storage layer's own overhead.

- Target: $board (Cortex-M3, emulated)
- Zephyr: $zephyr
- Compiler: $compiler
- Configuration: \`tests/footprint/iof.conf\` at $(git rev-parse --short=12 HEAD)

| Slot size (example) | Flash | RAM | Flag set storage (flash) |
|---|---|---|---|
${rows%$'\n'}
TABLE
