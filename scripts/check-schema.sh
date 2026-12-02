#!/usr/bin/env bash
# Checks every directory under protocol/vectors:
# - flag-set and report: each vector is a hex file; `#` starts a comment. The
#   directory is the root rule in protocol/iof.cddl. `ok-*` must validate and
#   `bad-*` must not. `cddl validate` exits 0 either way, so this reads its output.
# - signed-flag-set: checked by scripts/signed-vectors.py, with the keys in keys.
# `kinds` lists these directories once. A directory not in it fails the check,
# so a new one cannot go unchecked, and so does a missing one that is in it.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
command -v cddl >/dev/null || { echo "cddl not found: cargo install cddl --locked" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0
count=0
kinds=(flag-set report signed-flag-set keys)
for kind in "${kinds[@]}"; do
  [ -d "protocol/vectors/$kind" ] || { echo "protocol/vectors/$kind: missing"; failures=$((failures + 1)); }
done
for dir in protocol/vectors/*/; do
  root=$(basename "$dir")
  if [[ " ${kinds[*]} " != *" $root "* ]]; then
    echo "$dir: no check for this directory; add it to kinds in scripts/check-schema.sh"
    failures=$((failures + 1)); continue
  fi
  case "$root" in
    signed-flag-set) python3 scripts/signed-vectors.py check "$(command -v cddl)" || failures=$((failures + 1)); continue ;;
    keys) continue ;;
  esac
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
