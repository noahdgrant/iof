#!/usr/bin/env bash
# Publishes the Rust packages to crates.io at the release's version, each after the
# packages it depends on: iof-protocol, iof-guides (the guides iof-server and iof build in),
# iof-plugin-actions (what a plugin's action description is), iof-mcp (the MCP server's tools),
# iof-plugin (for writing plugins), iof-server,
# iof-client (the operator API's client), iof-cli (the `iof` command), iof-conformance, and the Rust bindings to the agent
# core, iof-agent-sys and iof-agent. The release workflow runs it from the tagged tree,
# after every other release step and before the release is published (docs/release.md).
#
#   scripts/publish-crates.sh <version>    such as 0.2.0
#
# iof-server's package holds the web application, so `cargo install` needs no Node.js:
# build it first (scripts/build-web.sh), or its publish fails. The built files are not
# committed, so its publish alone takes a tree with such files (--allow-dirty).
# A package whose version crates.io has already is skipped, so a repeated run publishes
# only what an earlier one did not. With no CARGO_REGISTRY_TOKEN it publishes nothing,
# prints a notice for the workflow's summary and passes, so the release still goes out.
# IOF_CRATES_INDEX names the index to ask (default: the crates.io sparse index).
# Exits 2 with no version, otherwise as the first `cargo publish` that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
version="${1:-}"
if [ -z "$version" ]; then
  echo "publish-crates: name the version to publish, such as 0.2.0" >&2
  exit 2
fi
if [ -z "${CARGO_REGISTRY_TOKEN:-}" ]; then
  echo "::notice title=crates.io::CARGO_REGISTRY_TOKEN is not set, so no package was published to crates.io (docs/release.md)"
  exit 0
fi
index="${IOF_CRATES_INDEX:-https://index.crates.io}"

# published <name>: whether crates.io has <name> at $version. Every name here is four
# letters or more, which the index files under <first two>/<next two>/<name>. curl tries
# again after a timeout, a refused connection, a 429 or a 5xx, and not after a 404.
published() {
  local entries
  entries="$(curl -fsS --retry 4 --retry-connrefused "$index/${1:0:2}/${1:2:2}/$1" 2>/dev/null)" || return 1
  grep -qF "\"vers\":\"$version\"" <<<"$entries"
}

# Each package with the directory of its Cargo workspace, dependencies first. Each
# directory's rust-toolchain.toml picks the toolchain, so cargo runs from there.
for entry in server:iof-protocol server:iof-guides server:iof-plugin-actions server:iof-mcp server:iof-plugin server:iof-server server:iof-client server:iof-cli tests/conformance:iof-conformance \
  agent/rust:iof-agent-sys agent/rust:iof-agent; do
  directory="${entry%%:*}"
  name="${entry#*:}"
  if published "$name"; then
    echo "$name $version is on crates.io already"
    continue
  fi
  if [ "$name" = iof-server ]; then
    (cd "$directory" && IOF_REQUIRE_UI=1 cargo publish --locked --allow-dirty -p "$name")
  else
    (cd "$directory" && cargo publish --locked -p "$name")
  fi
done
