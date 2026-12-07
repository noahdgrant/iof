#!/usr/bin/env bash
# Tests scripts/check-esp-idf.sh's refusal to run without an ESP-IDF; its run on QEMU is
# the esp-idf part of scripts/check.sh.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

status=0
out="$(env -u IDF_PATH scripts/check-esp-idf.sh 2>&1)" || status=$?
[ "$status" = 2 ] || { echo "FAIL: no IDF_PATH exits $status, want 2"; exit 1; }
[[ "$out" == *"set IDF_PATH"* ]] || { echo "FAIL: no IDF_PATH says: $out"; exit 1; }

status=0
IDF_PATH=/nonexistent scripts/check-esp-idf.sh >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || { echo "FAIL: a missing ESP-IDF exits $status, want 2"; exit 1; }
echo "check-esp-idf: all cases pass"
