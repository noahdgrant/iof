#!/usr/bin/env bash
# Tests scripts/footprint-table.py, which makes the release notes' table of the agent's
# costs (IOF-288, IOF-289, IOF-290): it has every platform with its board or emulator and
# schedule, and a platform or figure missing fails it. It also checks that the release
# workflow measures every platform and puts the table in the notes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-footprint-table: $1" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
table=scripts/footprint-table.py
platforms=(zephyr nuttx freertos threadx esp-idf baremetal linux)

for platform in "${platforms[@]}"; do
  printf 'build\t%s\tbuild of %s\n' "$platform" "$platform"
  printf 'size\t%s\t1024\t30000\t4000\n' "$platform"
  printf 'size\t%s\t4096\t30000\t7072\n' "$platform"
  printf 'verify\t%s\t299240\temulator of %s\n' "$platform" "$platform"
  printf 'writes\t%s\t168\t174\tschedule of %s\n' "$platform" "$platform"
done >"$work/rows"

got="$("$table" abc123 "$work/rows")"
[ "$(head -n 1 <<<"$got")" = "## Agent costs" ] || fail "the section's heading is not first: $got"
for line in "measured at abc123 by" \
  "| Zephyr | 1024 bytes | 30000 bytes | 4000 bytes | 2152 bytes | build of zephyr |" \
  "| Linux | 4096 bytes | 30000 bytes | 7072 bytes | 8608 bytes | build of linux |"; do
  grep -qF -- "$line" <<<"$got" || fail "the table has no \"$line\":
$got"
done
for pair in "Zephyr zephyr" "NuttX nuttx" "FreeRTOS freertos" "ThreadX threadx" "ESP-IDF esp-idf" \
  "Bare metal baremetal" "Linux linux"; do
  platform=${pair##* } name=${pair% *}
  grep -qxF "| $name | 299.2 ms | emulator of $platform |" <<<"$got" || fail "no signature check row for $name"
  grep -qxF "| $name | 168 | 174 | schedule of $platform |" <<<"$got" || fail "no writes row for $name"
done

# fails <case> <message> <rows file>
fails() {
  local status=0
  "$table" abc123 "$3" >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = 1 ] && [ ! -s "$work/out" ] || fail "$1: it exited $status and printed $(cat "$work/out")"
  grep -qF -- "$2" "$work/err" || fail "$1: it did not say \"$2\": $(cat "$work/err")"
}
for platform in "${platforms[@]}"; do
  for kind in build verify writes; do
    grep -v "^$kind	$platform	" "$work/rows" >"$work/short"
    fails "no $kind row for $platform" "no row for $kind $platform" "$work/short"
  done
  grep -v "^size	$platform	4096	" "$work/rows" >"$work/short"
  fails "no 4096-byte size for $platform" "no row for size $platform 4096" "$work/short"
done
{ cat "$work/rows"; printf 'verify\tzephyr\t1\tagain\n'; } >"$work/twice"
fails "a row twice" "a second row for verify zephyr" "$work/twice"
for row in 'verify\twindows\t1\tx' 'verify\tzephyr\t1' 'speed\tzephyr\t1\tx'; do
  { cat "$work/rows"; printf '%b\n' "$row"; } >"$work/bad"
  fails "the row $row" "not a row" "$work/bad"
done
sed 's/^verify\tlinux\t299240/verify\tlinux\tfast/' "$work/rows" >"$work/bad"
fails "a time that is no number" "not a number" "$work/bad"
fails "no rows file" "No such file" "$work/none"
status=0
"$table" abc123 >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no rows file named it exited $status, not 2"

workflow=.github/workflows/release.yml
for platform in "${platforms[@]}" writes; do
  grep -Eq "footprint\.sh $platform( |\"|\$)|for platform in [a-z -]*\b$platform\b" "$workflow" ||
    fail "$workflow does not measure $platform"
done
grep -qF 'scripts/footprint-table.py' "$workflow" || fail "$workflow does not make the table"
echo "footprint-table: every platform's figures are in the table, and a missing one fails it"
