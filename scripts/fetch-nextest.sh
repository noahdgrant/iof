#!/usr/bin/env bash
# Puts cargo-nextest, which splits the server's tests over CI's runners
# (scripts/test-server.sh), in a folder to add to PATH, checked against its checksum:
#
#   scripts/fetch-nextest.sh <folder>
#
# For x86_64 Linux, which CI's runners are.
set -euo pipefail
folder=${1:?the folder to put cargo-nextest in}
version=0.9.154
mkdir -p "$folder"
archive="$folder/cargo-nextest-$version.tar.gz"
"$(dirname "${BASH_SOURCE[0]}")/fetch-pinned.py" \
  "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$version/cargo-nextest-$version-x86_64-unknown-linux-musl.tar.gz" \
  20e8811cceb5e48aadaec635b5f8429933d358ab701891f2eebb31a8e1c080a1 "$archive"
tar -xzf "$archive" -C "$folder"
rm "$archive"
