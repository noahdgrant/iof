#!/usr/bin/env bash
# Spike: the encoded size of a signed flag set and of a report for a range of flag
# counts (IOF-51, IOF-52), with the repository's own encoders: the server's
# (server/iof-protocol) for the set, the agent core's for the report. Every flag name
# is 20 characters and the device ID 36 (a UUID). Prints a Markdown table.
#
#   run.sh [FLAGS...]    (default: 1 10 50 100 250 500)
#
# Needs cargo, CMake, a C compiler and OpenSSL 3, as the agent's own tests do.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
counts=("$@")
[ ${#counts[@]} -gt 0 ] || counts=(1 10 50 100 250 500)
device=0f8e6a52-3c1d-4b7e-9a65-2d4f7c8b1e90
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
CARGO_TARGET_DIR="$out/cargo" cargo build --quiet --manifest-path "$here/flag-set/Cargo.toml"
set_size="$out/cargo/debug/set-size-flag-set"

echo "| Flags | Signed set | Signed set, a version range on each flag | Full report | Report after the set |"
echo "|---|---|---|---|---|"
for n in "${counts[@]}"; do
  { cmake -S "$here/report" -B "$out/report-$n" -DFLAGS="$n" &&
    cmake --build "$out/report-$n"; } >"$out/report-$n.log" 2>&1 ||
    { cat "$out/report-$n.log" >&2; exit 1; }
  plain="$("$set_size" "$n" "$device" no "$out/set-$n.cbor")"
  limited="$("$set_size" "$n" "$device" yes "$out/set-$n-limits.cbor")"
  read -r full after < <("$out/report-$n/report" "$device" "$out/set-$n-limits.cbor")
  echo "| $n | $plain B | $limited B | $full B | $after B |"
done
