#!/usr/bin/env bash
# Gets the Node.js that builds the web application, at the version web/.node-version pins,
# so the checks need no Node.js on the machine.
#
#   scripts/fetch-node.sh <cache directory>
#
# The archive is downloaded into the cache directory, or taken from it, and checked either
# way against the checksum Node.js publishes beside it (scripts/fetch-pinned.py). It is
# unpacked there once, and the directory holding node and npm is printed, to put on PATH.
# For x86_64 and aarch64 Linux only. Exits 0, or 2 on bad usage or another machine, or as
# fetch-pinned.py or tar did.
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: scripts/fetch-node.sh <cache directory>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(cat "$root/web/.node-version")"
# The checksums are those in SHASUMS256.txt of this version; change them with it.
case "$(uname -m)" in
  x86_64) arch=x64 sha256=8cca2e7a67e8e7d21ba7929638b18c5ad1c77a3229c1105b687dd1522b7c3fc6 ;;
  aarch64) arch=arm64 sha256=9e5b85bcf94d014fa1790a3215f9d72974ad5832fa9f9b9459fa01d415fd30af ;;
  *) echo "fetch-node: no Node.js is pinned for $(uname -m)" >&2; exit 2 ;;
esac
name="node-v$version-linux-$arch"
url="${IOF_NODE_URL:-https://nodejs.org/dist/v$version/$name.tar.xz}"
sha256="${IOF_NODE_SHA256:-$sha256}"

mkdir -p "$1"
cache="$(cd "$1" && pwd)"
if [ ! -x "$cache/$name/bin/node" ]; then
  "$root/scripts/fetch-pinned.py" "$url" "$sha256" "$cache/$name.tar.xz"
  # Unpacked beside its place and moved there whole, so a run cut short leaves no half of it.
  unpacked="$(mktemp -d "$cache/unpack.XXXXXX")"
  trap 'rm -rf "$unpacked"' EXIT
  tar -xJf "$cache/$name.tar.xz" -C "$unpacked" --strip-components=1
  rm -rf "${cache:?}/$name"
  mv "$unpacked" "$cache/$name"
fi
echo "$cache/$name/bin"
