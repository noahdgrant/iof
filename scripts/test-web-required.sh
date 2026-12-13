#!/usr/bin/env bash
# Tests server/iof-server/build.rs, which embeds the built web application: without one the
# server builds all the same, unless IOF_REQUIRE_UI is set, as it is for the released image
# and the published crate, when the build fails. It compiles the build script alone, so it
# builds no server.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
(cd server && rustc --edition 2024 --crate-name build_script iof-server/build.rs -o "$work/build")

# run <IOF_REQUIRE_UI> <crate directory>: sets code, and leaves web_files.rs in $work/out.
run() {
  rm -rf "$work/out" && mkdir "$work/out"
  code=0
  IOF_REQUIRE_UI="$1" CARGO_MANIFEST_DIR="$2" OUT_DIR="$work/out" "$work/build" \
    >"$work/log" 2>&1 || code=$?
}
fail() { echo "test-web-required: $1" >&2; cat "$work/log" >&2; status=1; }

mkdir -p "$work/bare/web-dist" "$work/built/web-dist/app/assets"
echo page >"$work/built/web-dist/app/index.html"
echo script >"$work/built/web-dist/app/assets/index-a.js"

run "" "$work/bare"
[ "$code" = 0 ] && ! grep -q include_bytes "$work/out/web_files.rs" ||
  fail "no application: want a build that embeds nothing, exit $code"

run 1 "$work/bare"
[ "$code" != 0 ] && grep -q "holds no web application" "$work/log" ||
  fail "a required application that is missing: want the build to fail, exit $code"

run 1 "$work/built"
[ "$code" = 0 ] &&
  grep -qF '("assets/index-a.js", include_bytes!(' "$work/out/web_files.rs" &&
  grep -qF '("index.html", include_bytes!(' "$work/out/web_files.rs" ||
  fail "a built application: want both its files embedded, exit $code"

[ "$status" != 0 ] || echo "web-required: a release build fails without the application"
exit "$status"
