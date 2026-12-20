#!/usr/bin/env bash
# Tests scripts/release-build.sh, which the release workflow runs on a version tag: it
# needs a version, and it leaves an archive whose .sha256 verifies, holding exactly
# iof-server, iof, LICENSE and NOTICE, with both binaries static and runnable. Needs Docker.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-release-build: $1" >&2; exit 1; }

status=0
scripts/release-build.sh >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no version it exited $status, not 2"

# A version no release uses, so the test never overwrites a real archive in dist/.
version=0.0.0-check
name="iof-$version-$(uname -m)-unknown-linux-musl"
work="$(mktemp -d)"
trap 'rm -rf "$work" "dist/$name.tar.gz" "dist/$name.tar.gz.sha256"' EXIT

archive="$(scripts/release-build.sh "$version")"
[ "$archive" = "dist/$name.tar.gz" ] || fail "it printed \"$archive\", not dist/$name.tar.gz"
(cd dist && sha256sum -c --quiet "$name.tar.gz.sha256") || fail "the .sha256 does not verify"

contents="$(tar -tzf "$archive" | LC_ALL=C sort)"
expected="$(printf '%s\n' "$name/" "$name/LICENSE" "$name/NOTICE" "$name/iof" "$name/iof-server")"
[ "$contents" = "$expected" ] || fail "the archive holds:
$contents"

tar -C "$work" -xzf "$archive"
cmp -s LICENSE "$work/$name/LICENSE" || fail "LICENSE in the archive is not the repository's"
cmp -s NOTICE "$work/$name/NOTICE" || fail "NOTICE in the archive is not the repository's"
# The binaries print the version in their crate's Cargo.toml.
crate_version="$(sed -n 's/^version = "\(.*\)"$/\1/p' server/iof-server/Cargo.toml)"
for bin in iof-server iof; do
  file "$work/$name/$bin" | grep -Eq "static(ally|-pie) linked" ||
    fail "$bin is not statically linked: $(file "$work/$name/$bin")"
  printed="$("$work/$name/$bin" --version)" || fail "$bin --version failed"
  [ "$printed" = "$bin $crate_version" ] || fail "$bin --version printed \"$printed\""
done
echo "release-build: archive verifies, holds static iof-server and iof and LICENSE"
