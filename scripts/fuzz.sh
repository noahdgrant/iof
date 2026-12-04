#!/usr/bin/env bash
# Fuzzes one parser of the flag set for a fixed time (design: agent v1, Testing).
#
#   scripts/fuzz.sh <envelope|payload> <seconds> [crash directory]
#
# Builds the target in agent/fuzz with clang, AddressSanitizer and UBSan, seeds it with
# the shared test vectors (signed-flag-set for envelope, flag-set for payload) and the
# inputs under agent/fuzz/regressions/<target>, then runs it. A crash, a sanitizer
# finding or an input that takes longer than IOF_FUZZ_INPUT_TIMEOUT_S exits non-zero
# and leaves that input in the crash directory. IOF_FUZZ_BUILD names the build
# directory (default: $TMPDIR/iof-fuzz), which keeps the grown corpus and, by default,
# the crash directory.
# CC names the clang to use (default: clang).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

usage() {
  echo "usage: scripts/fuzz.sh <envelope|payload> <seconds> [crash directory]" >&2
  exit 2
}
[ $# -ge 2 ] && [ $# -le 3 ] || usage
target="$1" seconds="$2"
case "$target" in
  envelope) vectors=protocol/vectors/signed-flag-set ;;
  payload) vectors=protocol/vectors/flag-set ;;
  *) echo "scripts/fuzz.sh: no target '$target'; the targets are envelope and payload" >&2; exit 2 ;;
esac
[[ "$seconds" =~ ^[1-9][0-9]*$ ]] || { echo "scripts/fuzz.sh: seconds must be a whole number above 0, not '$seconds'" >&2; exit 2; }

build="${IOF_FUZZ_BUILD:-${TMPDIR:-/tmp}/iof-fuzz}"
crashes="$(realpath -m "${3:-$build/crashes/$target}")"
cmake -S agent -B "$build" -DIOF_FUZZ=ON -DCMAKE_C_COMPILER="${CC:-clang}" \
  -DCMAKE_BUILD_TYPE=RelWithDebInfo >/dev/null
cmake --build "$build" --target "fuzz_$target"

# libFuzzer reads raw bytes; the vectors are hex with `#` comment lines.
seeds="$build/seeds/$target" corpus="$build/corpus/$target"
rm -rf "$seeds"
mkdir -p "$seeds" "$corpus" "$crashes"
python3 - "$vectors" "$seeds" <<'PY'
import pathlib, sys
src, out = map(pathlib.Path, sys.argv[1:])
for vector in sorted(src.glob('*.hex')):
    lines = [l for l in vector.read_text().splitlines() if not l.startswith('#')]
    (out / vector.stem).write_bytes(bytes.fromhex(''.join(lines)))
PY
regressions="agent/fuzz/regressions/$target"
[ -d "$regressions" ] || regressions=""

# The corpus libFuzzer grows comes first; the seeds and regressions are only read.
"$build/fuzz/fuzz_$target" -max_total_time="$seconds" \
  -timeout="${IOF_FUZZ_INPUT_TIMEOUT_S:-10}" -artifact_prefix="$crashes/" \
  "$corpus" "$seeds" $regressions
# test: unit 91 path filter
