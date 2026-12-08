#!/usr/bin/env bash
# Uploads the ESP-IDF component to the ESP Component Registry as noahdgrant/iof at the
# release's version. The release workflow runs it from the tagged tree, in Espressif's
# image, which has compote (docs/release.md).
#
#   scripts/publish-esp-idf-component.sh <version>    such as 0.2.0
#
# It packs the component (scripts/pack-esp-idf-component.sh) and uploads that package. A
# version the registry has already passes, so a repeated run is safe; compote retries a
# request itself. With no IDF_COMPONENT_API_TOKEN it uploads nothing, prints a notice for
# the workflow's summary and passes, so the release still goes out.
# Exits 2 with no version, 1 when idf_component.yml carries another one, otherwise as the
# command that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
version="${1:-}"
if [ -z "$version" ]; then
  echo "publish-esp-idf-component: name the version to publish, such as 0.2.0" >&2
  exit 2
fi
if [ -z "${IDF_COMPONENT_API_TOKEN:-}" ]; then
  echo "::notice title=ESP Component Registry::IDF_COMPONENT_API_TOKEN is not set, so the component was not uploaded to the ESP Component Registry (docs/release.md)"
  exit 0
fi
dist="$(mktemp -d)"
trap 'rm -rf "$dist"' EXIT
scripts/pack-esp-idf-component.sh "$dist"
archive="$dist/iof_$version.tgz"
if [ ! -f "$archive" ]; then
  echo "publish-esp-idf-component: agent/ports/esp-idf/iof/idf_component.yml does not carry version $version" >&2
  exit 1
fi
compote component upload --namespace noahdgrant --name iof --archive "$archive" --allow-existing
