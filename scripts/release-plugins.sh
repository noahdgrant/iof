#!/usr/bin/env bash
# Builds the plugins that ship with the server, as WebAssembly components, and signs them
# for a release: dist/iof-plugin-<plugin>-<version>.wasm for each plugin under
# server/plugins whose Cargo.toml says `[package.metadata.iof] ships = true`, each with a .sha256 file beside it and, signed with IoF's publisher key, a .minisig file.
# It prints each component's path, one a line. An operator installs one with `iof plugin
# install` (docs/plugins.md). Needs Rust through rustup, which gets the target the toolchain
# file of server/ names.
#
# It runs in two steps, so the secret key is never in reach of the code that a build runs,
# such as a dependency's build script. The first builds and packs the plugins, and builds
# the signing tool as dist/sign-plugin; it refuses to run with a secret set. The second,
# --sign, runs that tool and builds nothing.
#
# Signing takes the text of the minisign secret key file in IOF_PUBLISHER_SECRET_KEY, and
# its password, if it has one, in IOF_PUBLISHER_PASSWORD. Without a secret key nothing is
# signed, which is a failure when IOF_REQUIRE_SIGNATURE is set and the server has a
# publisher key built in. IOF_PUBLISHER_PUB names another public key file than the
# server's, for a test.
#
# Usage: scripts/release-plugins.sh [--sign] <version>    (for example 0.1.0)
#        scripts/release-plugins.sh --list                  (the plugins that ship, one a line)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# The plugins that ship, by name without iof-plugin-, sorted. Read with Python and not cargo,
# since --sign runs no cargo.
shipped() {
  python3 - <<'PYTHON'
import glob
import tomllib

names = []
for manifest in glob.glob("server/plugins/*/Cargo.toml"):
    with open(manifest, "rb") as file:
        package = tomllib.load(file)["package"]
    if package.get("metadata", {}).get("iof", {}).get("ships") is True:
        names.append(package["name"].removeprefix("iof-plugin-"))
print("\n".join(sorted(names)))
PYTHON
}
if [ "${1:-}" = "--list" ] && [ $# -eq 1 ]; then
  shipped
  exit
fi
sign=
if [ "${1:-}" = "--sign" ]; then
  sign=1
  shift
fi
if [ $# -ne 1 ] || [ -z "$1" ]; then
  echo "usage: scripts/release-plugins.sh [--sign] <version>" >&2
  exit 2
fi
mapfile -t plugins < <(shipped)
[ "${#plugins[@]}" -gt 0 ] || { echo "release-plugins: no plugin under server/plugins ships" >&2; exit 1; }
name() { echo "iof-plugin-$1-$version.wasm"; }
version=$1

if [ -z "$sign" ]; then
  if [ -n "${IOF_PUBLISHER_SECRET_KEY:-}${IOF_PUBLISHER_PASSWORD:-}" ]; then
    echo "release-plugins: building runs third-party code, so give the secret key and its" \
      "password to --sign only" >&2
    exit 1
  fi
  mkdir -p dist
  packages=()
  for plugin in "${plugins[@]}"; do
    # A signature an earlier run left is of another build.
    rm -f "dist/$(name "$plugin").minisig"
    packages+=(-p "iof-plugin-$plugin")
  done
  (
    cd server/plugins
    cargo build --release --locked --target wasm32-wasip2 "${packages[@]}" >&2
    target="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
    for plugin in "${plugins[@]}"; do
      cp "$target/wasm32-wasip2/release/iof_plugin_${plugin//-/_}.wasm" "$OLDPWD/dist/$(name "$plugin")"
    done
  )
  (
    cd server
    cargo build --locked -p iof-server --example sign-plugin >&2
    target="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
    cp "$target/debug/examples/sign-plugin" "$OLDPWD/dist/sign-plugin"
  )
  for plugin in "${plugins[@]}"; do
    (cd dist && sha256sum "$(name "$plugin")" >"$(name "$plugin").sha256")
    echo "dist/$(name "$plugin")"
  done
  exit
fi

public="${IOF_PUBLISHER_PUB:-server/iof-server/iof-publisher.pub}"
for plugin in "${plugins[@]}"; do
  name="$(name "$plugin")"
  if [ ! -e "dist/$name" ]; then
    echo "release-plugins: there is no dist/$name: build it first, without --sign" >&2
    exit 1
  fi
done
for plugin in "${plugins[@]}"; do
  name="$(name "$plugin")"
  rm -f "dist/$name.minisig"
  if [ -n "${IOF_PUBLISHER_SECRET_KEY:-}" ]; then
    dist/sign-plugin "dist/$name" "$plugin" "$version" "$public" >&2
  elif [ -n "${IOF_REQUIRE_SIGNATURE:-}" ] && grep -qv -e '^untrusted comment:' -e '^[[:space:]]*$' "$public"; then
    echo "release-plugins: the server has a publisher key built in, so the plugin has to be" \
      "signed: set IOF_PUBLISHER_SECRET_KEY (docs/release.md)" >&2
    exit 1
  else
    echo "release-plugins: no IOF_PUBLISHER_SECRET_KEY, so $name is not signed" >&2
  fi
  echo "dist/$name"
done
