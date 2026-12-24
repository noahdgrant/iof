#!/usr/bin/env bash
# Builds the static iof-server and iof for this machine's architecture and packs them for
# a release: dist/iof-<version>-<arch>-unknown-linux-musl.tar.gz, holding both binaries
# and the licence, and a .sha256 file beside it. The binaries come from the `binaries`
# stage of the Dockerfile, the same build as the server image. Needs Docker.
#
# Usage: scripts/release-build.sh <version>    (for example 0.1.0)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ $# -ne 1 ] || [ -z "$1" ]; then
  echo "usage: scripts/release-build.sh <version>" >&2
  exit 2
fi
version=$1
name="iof-$version-$(uname -m)-unknown-linux-musl"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Its base image and crates are downloaded, so it is tried again as scripts/retry.sh says.
scripts/retry.sh docker build -q --build-arg CARGO_PROFILE_RELEASE_OPT_LEVEL --target binaries --output "type=local,dest=$work/$name" . >/dev/null
cp LICENSE NOTICE "$work/$name/"
mkdir -p dist
tar -C "$work" -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz" >"$name.tar.gz.sha256")
echo "dist/$name.tar.gz"
