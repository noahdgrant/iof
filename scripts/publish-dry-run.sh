#!/usr/bin/env bash
# Usage: scripts/publish-dry-run.sh <workspace directory>
# Runs `cargo publish --workspace --dry-run` there, as scripts/check.sh's packages part does.
# Cargo unpacks each packaged crate into $CARGO_HOME/registry/src/ and does not unpack it
# again while that directory exists. The workspace crates keep one version between
# releases, so a machine that has run the dry run before would build against an old copy
# of a crate's source. Cargo also reuses the build of a registry package whose name and
# version match. Remove the unpacked copies and those builds of the workspace's crates first.
set -euo pipefail
dir="${1:?usage: publish-dry-run.sh <workspace directory>}"
cd "$dir"
home="${CARGO_HOME:-$HOME/.cargo}"
# The unpacked copies are shared by every checkout on the machine, and each checkout's
# workspace crates have the same names and versions. Hold a lock across the removal and
# the dry run so that one run does not delete the copy another is compiling against.
mkdir -p "$home"
exec 9>"$home/.iof-publish-dry-run.lock"
flock 9
cargo metadata --no-deps --format-version 1 --locked |
  python3 -I -c '
import json, sys
for p in json.load(sys.stdin)["packages"]:
    print(p["name"], p["version"])
' | while read -r name version; do
  crate="$name-$version"
  # The builds of the crate, from the workspace and from the unpacked package alike.
  cargo clean --package "$name" >/dev/null 2>&1 || true
  for unpacked in "$home"/registry/src/*/"$crate"; do
    if [ -d "$unpacked" ]; then rm -rf "$unpacked"; fi
  done
done
cargo publish --workspace --dry-run --locked --allow-dirty
