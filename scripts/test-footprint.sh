#!/usr/bin/env bash
# Tests scripts/footprint.sh, whose table the release workflow puts in the release notes
# (IOF-100): it needs a Zephyr workspace, it names the build the figures come from, and
# it gives the agent's flash and RAM for both example storage settings, where the RAM of
# the larger one is larger by exactly its larger receive buffer, and the flash the two
# slots take in the storage partition is two slots of 256-byte pieces, each with its
# 13-byte record overhead. It also measures the board of the hardware tests with p256-m,
# which builds that board's overlay. Needs a Zephyr 4.3 workspace, as
# scripts/check-zephyr.sh does.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-footprint: $1" >&2; exit 1; }

empty="$(mktemp -d)"
trap 'rm -rf "$empty"' EXIT
# Without ZEPHYR_BASE it looks for the workspace scripts/zephyr-workspace.sh makes, here in a
# folder that has none.
status=0
env -u ZEPHYR_BASE XDG_DATA_HOME="$empty" scripts/footprint.sh >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no ZEPHYR_BASE and no workspace it exited $status, not 2"
status=0
scripts/footprint.sh mps2/an385 tests/signing-time/p256m.conf extra >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with three arguments it exited $status, not 2"
status=0
err="$(scripts/footprint.sh mps2/an385 no-such.conf 2>&1 >/dev/null)" || status=$?
[ "$status" = 2 ] || fail "with a configuration file that is not there it exited $status, not 2"
grep -qF "footprint: no configuration file no-such.conf" <<<"$err" || fail "a missing configuration file was not named: $err"

# A workspace that is not one fails the build, and the script with it.
status=0
ZEPHYR_BASE="$empty" scripts/footprint.sh >"$empty/out" 2>"$empty/err" || status=$?
[ "$status" = 1 ] || fail "with a failing build it exited $status, not 1"
[ ! -s "$empty/out" ] || fail "with a failing build it printed: $(cat "$empty/out")"
grep -qF "footprint: the without build failed" "$empty/err" || fail "a failing build did not say so"

table="$(scripts/footprint.sh)"
# The build the figures come from, one line each.
labels="$(grep -E '^- ' <<<"$table")"
[ "$(grep -c '' <<<"$labels")" = 4 ] && [ "$(sed -n '/^- Target/,/^- Configuration/p' <<<"$table")" = "$labels" ] ||
  fail "the build is not named in four lines:
$table"
for label in "- Target: mps2/an385 (Cortex-M3, emulated)" "- Zephyr: 4.3.0" "- Compiler: arm-zephyr-eabi-gcc" \
  "| Slot size (example) | Flash | RAM | Flag set storage (flash) |"; do
  grep -qF -- "$label" <<<"$table" || fail "the table has no \"$label\":
$table"
done
row() { grep -E "^\| $1 bytes \| [0-9]+ bytes \| [0-9]+ bytes \| [0-9]+ bytes \|$" <<<"$table" || fail "no row for $1:
$table"; }
small="$(row 1024)"
large="$(row 4096)"
ram() { awk -F'|' '{ print $4 }' <<<"$1" | tr -dc 0-9; }
flash() { awk -F'|' '{ print $3 }' <<<"$1" | tr -dc 0-9; }
storage() { awk -F'|' '{ print $5 }' <<<"$1" | tr -dc 0-9; }
[ "$(flash "$small")" -gt 0 ] || fail "the agent uses no flash: $small"
grew=$(($(ram "$large") - $(ram "$small")))
[ "$grew" = 3072 ] || fail "RAM grew by $grew bytes, not 3072, for a 3072-byte larger receive buffer"
# 2 x (1024 + 4 pieces x 13) and 2 x (4096 + 16 pieces x 13).
[ "$(storage "$small")" = 2152 ] || fail "the 1024-byte slots take $(storage "$small") bytes of storage, not 2152"
[ "$(storage "$large")" = 8608 ] || fail "the 4096-byte slots take $(storage "$large") bytes of storage, not 8608"

# The board of the hardware tests, with p256-m in place of mbedTLS's own P-256 code: its
# overlay gives the agent its partition there, the build names the real board and the
# added file, and the agent takes less flash than with Zephyr's default mbedTLS.
board_table="$(scripts/footprint.sh stm32l476g_disco tests/signing-time/p256m.conf)"
for label in "- Target: stm32l476g_disco (Cortex-M4)" \
  "- Configuration: \`tests/footprint/iof.conf\` and \`tests/signing-time/p256m.conf\` at"; do
  grep -qF -- "$label" <<<"$board_table" || fail "the board's table has no \"$label\":
$board_table"
done
table="$board_table"
board_small="$(row 1024)"
[ "$(flash "$board_small")" -lt "$(flash "$small")" ] ||
  fail "with p256-m on the board the agent takes no less flash than with Zephyr's default mbedTLS: $board_small, $small"
echo "footprint: names its build, RAM and storage move with the storage setting, and it measures the board of the hardware tests with p256-m"
