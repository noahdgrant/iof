#!/usr/bin/env bash
# Tests scripts/doc-links.py, which finds the repository's documents and their links: in
# a small tree, it finds a document's links, and skips documents under a directory whose
# name starts with a dot, under target/, Cargo's build output, where `cargo package`
# copies a package's README, and under node_modules/, the packages npm installs.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/doc-links.py"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/docs" "$work/.github" "$work/crate/target/package/crate-0.1.0" "$work/web/node_modules/dep"
printf '[guide](guide.md) [site](https://example.com) [here](#top)\n' >"$work/docs/index.md"
printf '[gone](missing.md)\n' >"$work/.github/notes.md"
printf '[gone](missing.md)\n' >"$work/crate/target/package/crate-0.1.0/README.md"
printf '[gone](missing.md)\n' >"$work/web/node_modules/dep/README.md"

want="$(printf 'docs/index.md\tguide.md\tdocs/guide.md')"
got="$(cd "$work" && python3 "$script")"
if [ "$got" != "$want" ]; then
  printf 'doc-links: expected\n%s\ngot\n%s\n' "$want" "$got" >&2
  exit 1
fi
echo "doc-links: the documents' links, without hidden directories, build output or installed packages"
