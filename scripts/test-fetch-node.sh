#!/usr/bin/env bash
# Tests scripts/fetch-node.sh with a small archive in place of Node.js's: it unpacks node
# and prints where it is, unpacks it only once, and unpacks nothing from an archive with
# the wrong checksum.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir -p "$work/node-x/bin"
printf '#!/bin/sh\necho fake node\n' >"$work/node-x/bin/node"
chmod +x "$work/node-x/bin/node"
tar -C "$work" -cJf "$work/node.tar.xz" node-x
sha="$(sha256sum "$work/node.tar.xz" | cut -d' ' -f1)"

# run <url> <sha256> <cache>: sets out (stdout) and code.
run() {
  code=0
  out="$(IOF_NODE_URL="$1" IOF_NODE_SHA256="$2" IOF_FETCH_RETRY_WAIT=0 \
    scripts/fetch-node.sh "$3" 2>"$work/err")" || code=$?
}
fail() { echo "test-fetch-node: $1" >&2; cat "$work/err" >&2; status=1; }

run "file://$work/node.tar.xz" "$sha" "$work/cache"
[ "$code" = 0 ] || fail "a good archive: exit $code, want 0"
[[ "$out" == "$work/cache/node-v$(cat web/.node-version)-linux-"*/bin ]] ||
  fail "a good archive: printed '$out'"
[ "$("$out/node" 2>&1)" = "fake node" ] || fail "a good archive: no node"
first="$out"

run "file://$work/no-such-file" "$sha" "$work/cache"
[ "$code" = 0 ] && [ "$out" = "$first" ] || fail "an unpacked one: want it with no download"

run "file://$work/node.tar.xz" "$(printf '0%.0s' {1..64})" "$work/wrong"
[ "$code" != 0 ] && [ -z "$out" ] || fail "a wrong checksum: exit 0 or printed"
[ -z "$(find "$work/wrong" -name node -type f)" ] || fail "a wrong checksum: unpacked"

[ "$status" != 0 ] || echo "fetch-node: every case passes"
exit "$status"
