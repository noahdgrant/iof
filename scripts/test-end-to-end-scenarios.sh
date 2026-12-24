#!/usr/bin/env bash
# Tests which end-to-end tests scripts/checks/end-to-end/run runs: all of them, or those of
# the scenarios IOF_E2E_SCENARIO names, as each shard of CI's End to end job does. The
# workflow's shards must together run each scenario once. The
# tests themselves are stubbed, so it needs no Zephyr.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "test-end-to-end-scenarios: $1" >&2; exit 1; }

run="$PWD/scripts/checks/end-to-end/run"
mkdir "$tmp/scripts" "$tmp/bin"
for test in test-end-to-end test-ble-end-to-end test-ble-radio test-end-to-end-serial test-end-to-end-mqtt \
  test-end-to-end-aws-shadow test-end-to-end-azure-twin; do
  printf '#!/usr/bin/env bash\necho "%s${*:+ $*}"\n' "$test" >"$tmp/scripts/$test.sh"
  chmod +x "$tmp/scripts/$test.sh"
done
printf '#!/bin/sh\n' >"$tmp/bin/mosquitto"
chmod +x "$tmp/bin/mosquitto"

# expect <scenario> <status> <output>: what the part does with that IOF_E2E_SCENARIO.
expect() {
  local status=0 output
  output="$(cd "$tmp" && env -u CI IOF_E2E_SCENARIO="$1" ZEPHYR_BASE=zephyr PATH="$tmp/bin:$PATH" \
    bash "$run" 2>&1)" || status=$?
  [ "$status" = "$2" ] && [ "$output" = "$3" ] ||
    fail "scenario '$1': status $status, wanted $2; output:
$output
wanted:
$3"
}

# only <scenarios>: what the part says when it leaves the other scenarios out.
only() { echo "End-to-end scenarios run, as IOF_E2E_SCENARIO names them: $1"; }

expect "" 0 "test-end-to-end
test-ble-end-to-end
test-ble-radio
test-end-to-end-serial
test-end-to-end-mqtt
test-end-to-end-aws-shadow
test-end-to-end-azure-twin"
expect lwm2m-1.0 0 "$(only lwm2m-1.0)
test-end-to-end 1.0"
expect lwm2m-1.1 0 "$(only lwm2m-1.1)
test-end-to-end 1.1"
expect ble 0 "$(only ble)
test-ble-end-to-end
test-ble-radio"
expect serial 0 "$(only serial)
test-end-to-end-serial"
expect mqtt 0 "$(only mqtt)
test-end-to-end-mqtt"
expect aws-shadow 0 "$(only aws-shadow)
test-end-to-end-aws-shadow"
expect azure-twin 0 "$(only azure-twin)
test-end-to-end-azure-twin"
expect "serial lwm2m-1.0" 0 "$(only "serial lwm2m-1.0")
test-end-to-end 1.0
test-end-to-end-serial"
unknown="scripts/checks/end-to-end/run: no scenario 'zigbee'; IOF_E2E_SCENARIO names some of lwm2m-1.0, lwm2m-1.1, ble, serial, mqtt, aws-shadow and azure-twin"
expect zigbee 2 "$unknown"

# CI's shards run each scenario once between them, and no other.
shards="$(sed -n 's/^            scenarios: //p' .github/workflows/check-end-to-end.yml | tr ' ' '\n' | sort)"
[ "$shards" = "$(printf '%s\n' lwm2m-1.0 lwm2m-1.1 ble serial mqtt aws-shadow azure-twin | sort)" ] ||
  fail "the shards in .github/workflows/check-end-to-end.yml do not run each scenario once: $shards"

# Change requests only read the caches, so that they cannot push main's out of the
# repository's cache: each step of the shards that saves one runs on a push alone, and none
# uses actions/cache itself, which saves by itself. saves prints each saving step's name and
# its condition.
job="$(awk '$0 == "  end-to-end:" { on = 1; next } on && /^  [^ #]/ { exit } on' \
  .github/workflows/check-end-to-end.yml)"
saves="$(awk '
  function step() { if (saving) print name ": " condition; name = condition = ""; saving = 0 }
  /^      - / { step() }
  sub(/^      - name: /, "") { name = $0; next }
  sub(/^        if: /, "") { condition = $0 }
  /uses: actions\/cache\/save@/ { saving = 1 }
  END { step() }' <<<"$job")"
for name in 'Save the Zephyr workspace' 'Save Maven and its repository' "Save the server's build" \
  'Save the builds'; do
  grep -q "^$name: " <<<"$saves" || fail "the shards have no step '$name' that saves a cache"
done
unguarded="$(grep -vE "^[^:]+: github\.event_name == 'push' && " <<<"$saves" || true)"
unguarded+="$(grep -F '||' <<<"$saves" || true)"
[ -z "$unguarded" ] || fail "a step of the shards saves a cache on more than a push: $unguarded"
! grep -qE 'uses: actions/cache@' <<<"$job" ||
  fail "a step of the shards uses actions/cache, which saves on a change request too"

# The image holds the compilers and the SDK, and the builds do not notice a new compiler at
# the same path, so no workspace or build made by another image may be restored. The keys,
# and every restore key that starts as a builds' key does, name it.
for line in 'key: zephyr-ws-' 'echo "tools=e2e-build-' 'echo "server-tools=e2e-server-'; do
  grep -F "$line" .github/workflows/check-end-to-end.yml | grep -qF '${{ matrix.image }}' ||
    fail "the cache key at '$line' in .github/workflows/check-end-to-end.yml does not name the image"
done
echo "test-end-to-end-scenarios: passed"
