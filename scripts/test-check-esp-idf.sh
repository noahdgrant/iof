#!/usr/bin/env bash
# Tests that scripts/check-esp-idf.sh and scripts/test-esp-idf-sample.sh refuse to run
# without an ESP-IDF; their runs on QEMU are the esp-idf and esp-idf-sample parts of
# scripts/check.sh.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

for script in scripts/check-esp-idf.sh scripts/test-esp-idf-sample.sh; do
  status=0
  out="$(env -u IDF_PATH "$script" 2>&1)" || status=$?
  [ "$status" = 2 ] || { echo "FAIL: $script with no IDF_PATH exits $status, want 2"; exit 1; }
  [[ "$out" == *"set IDF_PATH"* ]] || { echo "FAIL: $script with no IDF_PATH says: $out"; exit 1; }

  status=0
  IDF_PATH=/nonexistent "$script" >/dev/null 2>&1 || status=$?
  [ "$status" = 2 ] || { echo "FAIL: $script with a missing ESP-IDF exits $status, want 2"; exit 1; }
done
echo "check-esp-idf: all cases pass"
