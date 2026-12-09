#!/usr/bin/env bash
# Tests scripts/release-plugins.sh, which the release workflow runs on a version tag: it
# needs a version, and it leaves a WebAssembly component whose .sha256 verifies. Needs Rust
# with the wasm32-wasip2 target, as the server part does.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-release-plugins: $1" >&2; exit 1; }

status=0
scripts/release-plugins.sh >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no version it exited $status, not 2"

# A version no release uses, so the test never overwrites a real file in dist/.
version=0.0.0-check
name="iof-plugin-rollout-schedules-$version.wasm"
trap 'rm -f "dist/$name" "dist/$name.sha256"' EXIT

file="$(scripts/release-plugins.sh "$version")"
[ "$file" = "dist/$name" ] || fail "it printed \"$file\", not dist/$name"
(cd dist && sha256sum -c --quiet "$name.sha256") || fail "the .sha256 does not verify"
# A component begins with the WebAssembly magic number and the component layer's version.
header="$(head -c 8 "$file" | od -An -tx1 | tr -d ' \n')"
[ "$header" = "0061736d0d000100" ] || fail "it is not a WebAssembly component: $header"
echo "release-plugins: the component builds and its .sha256 verifies"
