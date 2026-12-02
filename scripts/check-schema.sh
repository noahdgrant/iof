#!/usr/bin/env bash
# Checks every vector under protocol/vectors against protocol/iof.cddl.
# A vector is a hex file; `#` starts a comment. Its directory is the root rule.
# `ok-*` must validate and `bad-*` must not. `cddl validate` exits 0 either way,
# so this script reads its output.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
command -v cddl >/dev/null || { echo "cddl not found: cargo install cddl --locked" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0
count=0
for dir in protocol/vectors/*/; do
  root=$(basename "$dir")
  { echo "root = $root"; cat protocol/iof.cddl; } > "$work/schema.cddl"
  for vector in "$dir"*.hex; do
    name=$(basename "$vector" .hex)
    sed 's/#.*//' "$vector" | xxd -r -p > "$work/message.cbor"
    result=$(cddl validate --cddl "$work/schema.cddl" --cbor "$work/message.cbor" 2>&1 || true)
    count=$((count + 1))
    case "$name" in
      ok-*)  want=pass ;;
      bad-*) want=fail ;;
      *) echo "$vector: name must start with ok- or bad-"; failures=$((failures + 1)); continue ;;
    esac
    if grep -q 'is successful' <<<"$result"; then got=pass; else got=fail; fi
    if [ "$got" != "$want" ]; then
      echo "$vector: expected $want, got $got"; echo "$result"
      failures=$((failures + 1))
    fi
  done
done
[ "$failures" -eq 0 ] || exit 1
echo "schema agrees: $count vectors"
