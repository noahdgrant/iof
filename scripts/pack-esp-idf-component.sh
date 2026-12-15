#!/usr/bin/env bash
# Packs agent/ports/esp-idf/iof for the ESP Component Registry. In the checkout the
# component builds the core, the chip layer and the FreeRTOS task from their own
# folders under agent/; a package can hold nothing outside the component, so they go into
# its agent/ folder, laid out as in the repository, which the component's CMakeLists.txt
# looks for first.
#
#   scripts/pack-esp-idf-component.sh <directory>
#
# Writes <directory>/iof_<version>.tgz, <version> as idf_component.yml gives it. It needs
# compote, which an ESP-IDF's export.sh puts on PATH. Exits 2 with no directory or no
# compote.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ -z "${1:-}" ]; then
  echo "pack-esp-idf-component: name the directory to write the package to" >&2
  exit 2
fi
if ! command -v compote >/dev/null; then
  echo "pack-esp-idf-component: no compote on PATH: source an ESP-IDF's export.sh" >&2
  exit 2
fi
mkdir -p "$1"
destination="$(cd "$1" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

component=agent/ports/esp-idf/iof
# Only tracked files, so nothing a local build left behind is published.
git ls-files -z "$component" agent/download.cmake agent/zcbor.cmake agent/core/sources.cmake agent/core/iof_flags.cmake \
  agent/core/include \
  agent/core/src agent/ports/chip/include agent/ports/chip/src agent/ports/freertos-common/include/iof/freertos_task.h \
  agent/ports/freertos-common/src/freertos_task.c |
  while IFS= read -r -d '' file; do
    case $file in
      "$component"/*) target="$stage/${file#"$component"/}" ;;
      *) target="$stage/$file" ;;
    esac
    mkdir -p "${target%/*}"
    cp "$file" "$target"
  done
cp LICENSE NOTICE "$stage/"
compote component pack --project-dir "$stage" --name iof --dest-dir "$destination"
