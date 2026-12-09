#!/usr/bin/env bash
# Builds the plugins that ship with the server, as WebAssembly components, and packs them
# for a release: dist/iof-plugin-rollout-schedules-<version>.wasm, and a .sha256 file
# beside it. An operator installs the file with `iof plugin install rollout-schedules`
# (docs/plugins.md). Needs Rust through rustup, which gets the target the toolchain file
# of server/ names.
#
# Usage: scripts/release-plugins.sh <version>    (for example 0.1.0)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ $# -ne 1 ] || [ -z "$1" ]; then
  echo "usage: scripts/release-plugins.sh <version>" >&2
  exit 2
fi
name="iof-plugin-rollout-schedules-$1.wasm"
(
  cd server/plugins
  cargo build --release --locked --target wasm32-wasip2 -p iof-plugin-rollout-schedules >&2
  target="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
  mkdir -p "$OLDPWD/dist"
  cp "$target/wasm32-wasip2/release/iof_plugin_rollout_schedules.wasm" "$OLDPWD/dist/$name"
)
(cd dist && sha256sum "$name" >"$name.sha256")
echo "dist/$name"
