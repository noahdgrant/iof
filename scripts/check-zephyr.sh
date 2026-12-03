#!/usr/bin/env bash
# Builds the Zephyr package into its test applications on Zephyr's native_sim and runs
# the tests there, then checks that each setting IoF has no default for stops the build
# when it is missing or wrong. Needs a Zephyr 4.3 workspace: ZEPHYR_BASE names its
# zephyr folder, and the Zephyr SDK and the workspace's Python packages are installed.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
: "${ZEPHYR_BASE:?set ZEPHYR_BASE to the zephyr folder of a Zephyr 4.3 workspace}"
app=agent/zephyr/tests/platform
# Twister renames an outdir that exists, so it gets one inside the temporary folder.
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
python3 "$ZEPHYR_BASE/scripts/twister" --testsuite-root agent/zephyr/tests \
  --platform native_sim --outdir "$out/twister" --inline-logs

# must_fail <name> <message> <setting to drop or set>... [-- <cmake args>...]
# Builds the agent library of the test application $app with its prj.conf less each CONFIG_X
# named and plus each CONFIG_X=v given, and passes when the build fails with <message>.
failures=0
must_fail() {
  local name=$1 message=$2 dir="$out/$1" conf="$out/$1.conf"
  shift 2
  cp "$app/prj.conf" "$conf"
  while [ $# -gt 0 ] && [ "$1" != -- ]; do
    sed -i "/^${1%%=*}=/d" "$conf"
    case $1 in *=*) echo "$1" >>"$conf" ;; esac
    shift
  done
  [ $# -gt 0 ] && shift
  if { cmake -GNinja -S "$app" -B "$dir" -DBOARD=native_sim -DCONF_FILE="$conf" "$@" &&
    cmake --build "$dir" --target iof; } >"$dir.log" 2>&1; then
    echo "FAIL build_$name: built, but should fail with: $message"
    failures=$((failures + 1))
  elif ! grep -qF -- "$message" "$dir.log"; then
    echo "FAIL build_$name: failed without: $message"
    cat "$dir.log"
    failures=$((failures + 1))
  else
    echo "PASS build_$name"
  fi
}

for setting in IOF_RETAINED_SIZE IOF_RECEIVE_BUFFER_SIZE IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE \
  IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S; do
  message="Set CONFIG_$setting to a whole number above 0"
  must_fail "no_$setting" "$message" "CONFIG_$setting"
  must_fail "zero_$setting" "$message" "CONFIG_$setting=0"
done
must_fail negative_contact_limit "Set CONFIG_IOF_CONTACT_LIMIT_S to a whole number above 0" \
  CONFIG_IOF_CONTACT_LIMIT_S=-5 CONFIG_IOF_CONTACT_SAVE_S=-10
must_fail contact_save_at_limit '#error "IOF_CONTACT_SAVE_S must be shorter than IOF_CONTACT_LIMIT_S"' \
  CONFIG_IOF_CONTACT_SAVE_S=3600
# The test application declares two flags, so its read marks need 20 bytes.
must_fail retained_too_small "CONFIG_IOF_RETAINED_SIZE is too small for the declared flags" \
  CONFIG_IOF_RETAINED_SIZE=19
must_fail read_marks_in_flash '#error "IOF_READ_MARKS_IN_FLASH is not supported yet' \
  CONFIG_IOF_READ_MARKS_IN_FLASH=y
: >"$out/no_chosen.overlay"
must_fail no_chosen_partition '#error "Set the devicetree chosen node iof,partition' \
  -- -DDTC_OVERLAY_FILE="$out/no_chosen.overlay"

# The LwM2M transport's settings, in the application that uses it (IOF-102).
app=agent/zephyr/tests/lwm2m
for setting in IOF_LWM2M_OBJECT_ID IOF_LWM2M_REPORT_SIZE; do
  message="Set CONFIG_$setting to a whole number above 0"
  must_fail "no_$setting" "$message" "CONFIG_$setting"
  must_fail "zero_$setting" "$message" "CONFIG_$setting=0"
done
must_fail object_id_past_16_bits "Set CONFIG_IOF_LWM2M_OBJECT_ID to an LwM2M object ID from 1 to 65534" \
  CONFIG_IOF_LWM2M_OBJECT_ID=65535
[ "$failures" -eq 0 ]
