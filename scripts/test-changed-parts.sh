#!/usr/bin/env bash
# Tests scripts/changed-parts.sh, which tells CI which parts of the checks a change
# request runs: in a repository made for each case, a change to the files of one part
# runs that part alone, a change to a file the parts share runs the parts that read it,
# a change to a list of patterns or to a part's own files runs only the parts it concerns and
# docs, which checks the lists, a change to how the checks are chosen or run runs every part,
# as a push does, while another workflow runs only the parts that read it, a file a part
# leaves out with a ! pattern, such as a server test file, does not run that part, and a file
# no pattern matches runs docs, whose check (--unlisted) fails naming it. The parts
# are those declared under scripts/checks/. A case
# made with case_ names only the parts in `known`, so a part added later, whatever it reads,
# changes no case; one that says a change runs these parts and no other names them all.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/changed-parts.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
# shellcheck source=scripts/checks/lib.sh
every="$(. scripts/checks/lib.sh && parts_in scripts/checks)"
known=" docs protocol core rust-agent baremetal freertos threadx nuttx linux zephyr esp-idf esp-idf-host server conformance earlier-connectors tcp mqtt ble-gateway ble-android image lwm2m-leshan end-to-end fuzz web ui postgres "
# The parts that run devices or connectors against the server, beside those in `known`, which
# a case made with server_case names too.
devices=" flag-sync linux-sample nuttx-sample baremetal-sample threadx-sample freertos-sample "
devices+="rust-agent-sample esp-idf-sample poor-link load aws-shadow azure-twin quickstart demo "

# only_known <parts> [<more parts>]: those of them that are in `known`, or in the second list.
only_known() {
  local part
  for part in $1; do [[ "$known${2:-}" != *" $part "* ]] || echo "$part"; done
}

# expect <case> <want> <got>
expect() {
  if [ "$2" != "$3" ]; then
    printf '%s: expected\n%s\ngot\n%s\n' "$1" "$2" "$3"
    failures=$((failures + 1))
  fi
}

# A repository with one commit, the base, which a case changes.
git init -q "$work/origin"
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q --allow-empty -m base
base="$(git -C "$work/origin" rev-parse HEAD)"

# parts <name> <changed file>...: the parts a change to those files runs, in a clone
# named <name>.
parts() {
  local repo="$work/$1"
  shift
  git clone -q "$work/origin" "$repo"
  for file in "$@"; do
    mkdir -p "$repo/$(dirname "$file")"
    echo changed >"$repo/$file"
  done
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m change
  (cd "$repo" && "$script" "$base")
}

# case <name> <want, one part per line> <changed file>...
case_() {
  local name=$1 want=$2
  shift 2
  local got
  got="$(parts "$name" "$@")"
  expect "$name" "$(only_known "$want")" "$(only_known "$got")"
}

# server_case <name> <want, one part per line> <changed file>...: as case_, but the parts in
# `devices` count too.
server_case() {
  local name=$1 want=$2
  shift 2
  local got
  got="$(parts "$name" "$@")"
  expect "$name" "$(only_known "$want" "$devices")" "$(only_known "$got" "$devices")"
}

# only <name> <want, every part it runs> <changed file>...
only() {
  local name=$1 want=$2
  shift 2
  expect "$name" "$want" "$(parts "$name" "$@")"
}

# commit <repository>
commit() {
  git -C "$1" add -A
  git -C "$1" -c user.name=t -c user.email=t@t commit -q --allow-empty -m change
}

# edit <name> <want, every part it runs> <file>...: what a line added to each of those files,
# as this repository has them, runs.
edit() {
  local name=$1 want=$2 repo="$work/$1" file at
  shift 2
  git clone -q "$work/origin" "$repo"
  for file; do
    mkdir -p "$repo/$(dirname "$file")"
    [ ! -f "$file" ] || cp "$file" "$repo/$file"
  done
  commit "$repo"
  at="$(git -C "$repo" rev-parse HEAD)"
  for file; do echo '# changed' >>"$repo/$file"; done
  commit "$repo"
  expect "$name" "$want" "$(cd "$repo" && "$script" "$at")"
}

# declaration <name> <want, every part it runs> <before> <after> [--worktree]: what a change
# to a sample's check-paths runs, from one content to the other, `-` for no file. With
# --worktree the change is not committed.
declaration() {
  local repo="$work/$1" list=samples/new/app/check-paths at
  git clone -q "$work/origin" "$repo"
  mkdir -p "$repo/samples/new/app"
  [ "$3" = - ] || printf '%s' "$3" >"$repo/$list"
  commit "$repo"
  at="$(git -C "$repo" rev-parse HEAD)"
  if [ "$4" = - ]; then rm "$repo/$list"; else printf '%s' "$4" >"$repo/$list"; fi
  [ "${5:-}" = --worktree ] || commit "$repo"
  expect "$1" "$2" "$(cd "$repo" && "$script" ${5:+"$5"} "$at")"
}

# worktree <name> <want> <committed file> <changed file> <untracked file>: with --worktree,
# a change not yet committed and a new file count, beside the committed one.
worktree() {
  local repo="$work/$1"
  git clone -q "$work/origin" "$repo"
  mkdir -p "$repo/$(dirname "$3")" "$repo/$(dirname "$4")" "$repo/$(dirname "$5")"
  echo committed >"$repo/$3"
  echo committed >"$repo/$4"
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m change
  echo changed >>"$repo/$4"
  echo new >"$repo/$5"
  local got
  got="$(cd "$repo" && "$script" --worktree "$base")"
  expect "$1" "$(only_known "$2")" "$(only_known "$got")"
}

case_ one-part 'protocol' scripts/test-check-schema.sh
case_ lwm2m-leshan $'lwm2m-leshan\nend-to-end' connectors/lwm2m-leshan/src/main/java/dev/iof/connector/leshan/IofClient.java
# A manifest carries the release version, which the docs part checks.
case_ manifest $'docs\nlwm2m-leshan\nend-to-end' connectors/lwm2m-leshan/pom.xml
case_ ble-android 'ble-android' connectors/ble-android/src/main/java/dev/iof/connector/phone/Store.java
# The Android BLE gateway builds with Leshan's Maven wrapper.
case_ shared-wrapper $'ble-android\nlwm2m-leshan\nend-to-end' connectors/lwm2m-leshan/mvnw
case_ documents-only 'docs' research/notes.md README.md
# The suite's tests open the adapters, and earlier-connectors runs them as well.
case_ tcp $'conformance\nearlier-connectors\ntcp\nend-to-end' connectors/tcp/adapter.py
case_ serial $'conformance\nearlier-connectors\ntcp\nend-to-end' connectors/serial/adapter.py
case_ server $'server\npostgres\nconformance\nearlier-connectors\nmqtt\nble-gateway\nble-android\nimage\nend-to-end' \
  server/iof-server/src/main.rs
# The operator API's routes under src/api/ and the migrations run no part that runs devices or
# connectors against the server: the server and postgres parts test them, and the image holds
# the server. The design's tables quote the templates' routes, so docs runs too.
server_case operator-api $'docs\nserver\npostgres\nimage' server/iof-server/src/api/templates.rs
server_case migration $'server\npostgres\nimage' server/iof-server/migrations/0048_x.sql \
  server/iof-server/migrations-postgres/0048_x.sql
# What a device or a connector meets still runs each part that runs one: the sets a check-in
# takes.
server_case device-facing "$(printf '%s\n' server postgres flag-sync conformance earlier-connectors \
  linux-sample nuttx-sample baremetal-sample threadx-sample freertos-sample rust-agent-sample \
  esp-idf-sample poor-link load mqtt aws-shadow azure-twin ble-gateway ble-android image \
  quickstart demo end-to-end)" server/iof-server/src/sets.rs
case_ fuzz-target 'fuzz' tests/fuzz/flag_set_fuzz.c
case_ fuzz-script 'fuzz' scripts/fuzz.sh
# Jobs of many parts install with it, so a change to it must run in each of them.
case_ apt-install "$every" scripts/apt-install.sh
case_ arm-toolchain $'rust-agent\nnuttx' scripts/fetch-arm-toolchain.sh
# Zephyr's part checks that its release is the one Zephyr names.
only zephyr-sdk $'ci\nbaremetal\nfreertos\nthreadx\nzephyr' scripts/fetch-zephyr-sdk.sh
# The core runs every platform, and its edges say no more than each part's own list: what a
# platform builds of the layers they share, below, is written out for each layer.
core_parts=$'docs\ncore\nrust-agent\nbaremetal\nfreertos\nthreadx\nnuttx\nlinux\nzephyr\nesp-idf\nesp-idf-host\nend-to-end\nfuzz'
case_ agent-core "$core_parts" agent/core/src/iof.c
only core-tests-folder $'docs\ncore\nbaremetal\nfreertos\nthreadx\nnuttx\nesp-idf-host\nfuzz' agent/CMakeLists.txt

# A layer several platforms build runs the core part, which has its tests, and each platform
# that builds it. The task on a FreeRTOS kernel is FreeRTOS's and ESP-IDF's.
only chip-layer $'docs\ncore\nbaremetal\nfreertos\nthreadx\nesp-idf\nesp-idf-host\nbaremetal-sample\nthreadx-sample\nfreertos-sample\nesp-idf-sample' \
  agent/ports/chip/src/chip.c
only chip-example $'docs\ncore\nbaremetal\nfreertos\nthreadx' \
  agent/ports/chip/examples/stm32l476/src/chip_stm32l476.c
only signature-example $'docs\ncore\nbaremetal\nfreertos\nthreadx' \
  agent/ports/chip/examples/p256m/src/p256m_verify.c
# What the MQTT samples of the computer share: the core part, which has the layer, and each
# sample.
only computer-example $'docs\ncore\nbaremetal-sample\nthreadx-sample\nfreertos-sample' \
  agent/ports/chip/examples/coremqtt/coremqtt.cmake
only computer-chip $'docs\ncore\nbaremetal-sample\nthreadx-sample\nfreertos-sample' \
  agent/ports/chip/examples/posix/src/chip_posix.c
only freertos-common $'docs\ncore\nfreertos\nesp-idf\nesp-idf-host\nfreertos-sample\nesp-idf-sample' \
  agent/ports/freertos-common/src/freertos_task.c
case_ posix-layer $'docs\ncore\nbaremetal\nfreertos\nthreadx\nnuttx\nlinux\nesp-idf-host' \
  agent/ports/posix/src/posix_port.c
case_ test-platform $'core\nbaremetal\nfreertos\nthreadx\nnuttx\nesp-idf\nesp-idf-host' \
  agent/test-support/platform/src/test_platform.c

# Each platform has checks of its own. A platform is each folder of agent/ports/, samples/ and
# tests/footprint/ that the core part does not read, and its parts are the one of its name and
# those whose names start with it and a hyphen. A file of its folders runs at least one of
# them and no other platform's, nor the core's. So FreeRTOS and ESP-IDF, which share the kernel
# and that task, run neither the other's. Docs reads the files the documents quote.
# Three platforms have parts of other names too: the end-to-end part's devices run Zephyr, the
# poor-link part's is built from the Rust bindings, and the quickstart's and the demo
# image's are the Linux sample.
declare -A more_parts=([zephyr]=end-to-end [embassy]='rust-agent rust-agent-sample poor-link' [linux]='quickstart demo')
platform_of() {
  case "$1" in
    agent/rust/*) echo embassy ;;
    # The footprint of what has a chip struct, and the pieces every platform's takes.
    tests/footprint/chip/* | tests/footprint/common/* | tests/footprint/src/*) ;;
    tests/footprint/writes/* | tests/footprint/boards/*) ;;
    agent/ports/*/* | tests/footprint/*/*) cut -d/ -f3 <<<"$1" ;;
    tests/end-to-end/nuttx-serial-device/*) echo nuttx ;;
    tests/end-to-end/threadx-serial-device/*) echo threadx ;;
    samples/quickstart/* | samples/demo/*) ;;
    samples/*/*) cut -d/ -f2 <<<"$1" ;;
  esac
}
git ls-files -z --cached --others --exclude-standard -- agent samples tests/footprint tests/end-to-end |
  while IFS= read -r -d '' file; do
    case "$file" in *.md | */check-paths) continue ;; esac
    [ ! -f "$file" ] || printf '%s\0' "$file"
  done >"$work/files"
"$script" --readers <"$work/files" | tr '\0' '\n' >"$work/readers"
declare -A run_by=() platforms=()
while IFS=$'\t' read -r owner path; do run_by[$path]+=" $owner"; done <"$work/readers"
while IFS= read -r -d '' file; do
  platform="$(platform_of "$file")"
  # A shared layer, which the core part tests.
  if [[ -z "$platform" || "$file" == agent/ports/* && " ${run_by[$file]:-} " == *" core "* ]]; then
    continue
  fi
  platforms[$platform]=1
  own="" others=""
  for part in ${run_by[$file]:-}; do
    if [[ "$part" == "$platform" || "$part" == "$platform"-* || " ${more_parts[$platform]:-} " == *" $part "* ]]; then
      own+=" $part"
    elif [ "$part" != docs ]; then
      others+=" $part"
    fi
  done
  [[ -n "$own" && -z "$others" ]] ||
    expect "$file" "parts of $platform alone" "its own:$own; others:$others"
done <"$work/files"
expect every-platform "baremetal embassy esp-idf freertos linux nuttx threadx zephyr" \
  "$(printf '%s\n' "${!platforms[@]}" | LC_ALL=C sort | paste -sd' ')"
only freertos-alone $'docs\nfreertos\nfreertos-sample' agent/ports/freertos/src/freertos_port.c \
  samples/freertos/mqtt/src/main.c
# The bare metal MQTT transport and its sample run bare metal's parts and no other
# platform's.
only baremetal-mqtt-transport $'docs\nbaremetal\nbaremetal-sample' agent/ports/baremetal/src/baremetal_mqtt.c
only baremetal-mqtt-sample $'docs\nbaremetal-sample' samples/baremetal/mqtt/src/main.c
# The ThreadX MQTT transport and its sample run ThreadX's parts and no other platform's.
only threadx-mqtt-transport $'docs\nthreadx\nthreadx-sample' agent/ports/threadx/src/threadx_mqtt.c
only threadx-mqtt-sample $'docs\nthreadx-sample' samples/threadx/mqtt/src/main.c
only esp-idf-alone $'docs\nesp-idf\nesp-idf-host\nesp-idf-sample' agent/ports/esp-idf/iof/src/esp_idf_port.c
only esp-idf-tests-alone 'esp-idf-host' agent/ports/esp-idf/test/esp_idf_port_test.c
# A guide IoF ships is built into the server, iof and the MCP server, so it runs the server
# part; the other parts that build them have it in their reads files. A document under
# docs/agents/ is no guide.
only linux-guide $'docs\nsite\nlinux\nserver' docs/linux.md
# The publish test, in docs, packs the component with the real script.
case_ pack-esp-idf-component $'docs\nesp-idf' scripts/pack-esp-idf-component.sh
case_ nuttx-sample $'docs\nnuttx' samples/nuttx/serial/src/main.c
# The NuttX builds share how they fetch and configure NuttX.
only nuttx-lib $'nuttx\nnuttx-sample' scripts/nuttx-lib.sh
case_ doc-links 'docs' scripts/doc-links.py
# scripts/check-zephyr.sh builds the end-to-end device for the board of the hardware tests.
case_ end-to-end-device $'zephyr\nend-to-end' tests/end-to-end/device/prj.conf
case_ end-to-end-serial-device $'zephyr\nend-to-end' tests/end-to-end/serial-device/prj.conf
# The end-to-end tests on native_sim and on the board share their library.
case_ end-to-end-lib $'docs\nend-to-end' scripts/end-to-end-lib.sh
worktree worktree $'docs\nprotocol\nlwm2m-leshan\nend-to-end' README.md scripts/test-check-schema.sh \
  connectors/lwm2m-leshan/src/main/java/dev/iof/connector/leshan/New.java
case_ protocol $'protocol\ncore\nrust-agent\nbaremetal\nfreertos\nthreadx\nnuttx\nlinux\nzephyr\nesp-idf\nesp-idf-host\nserver\npostgres\nconformance\nearlier-connectors\nmqtt\nble-gateway\nble-android\nend-to-end\nfuzz' \
  protocol/vectors/flag-set/new.cbor
# The suite's own tests run in its part and among the connector workspaces' tests; the
# connectors build the suite but run none of its tests.
case_ connector-tests $'conformance\nearlier-connectors' tests/conformance/tests/suite.rs
case_ check-script "$every" scripts/check.sh research/notes.md
case_ shared-path-list "$every" scripts/checks/shared-paths.txt
case_ part-library "$every" scripts/checks/lib.sh
case_ choosing-script "$every" scripts/changed-parts.sh
# A part's own files run it and docs, which checks how a part is declared; those of a part
# that is gone, docs alone.
only part-run $'docs\nserver' scripts/checks/server/run
only part-declaration $'docs\nserver' scripts/checks/server/description scripts/checks/server/job
only part-gone 'docs' scripts/checks/gone/run
# The test of the choice, which scripts/check.sh runs, and .nightshift/check, which it reads,
# on every run, run docs, which checks the lists.
only choice-test 'docs' scripts/test-changed-parts.sh
only check-command $'docs\nci' .nightshift/check
# The workflow that chooses the parts runs every part. Another runs the parts that read it,
# and ci, which checks how every workflow installs: the release workflow's footprint table is
# tested in core, and a document links to the website's. check.yml only calls the jobs'
# workflows, as the cases below hold it to, so it runs no part that builds anything, and a
# job's workflow runs that job's parts and no other.
only check-workflow 'ci' .github/workflows/check.yml
only job-workflow $'ci\nweb\nui' .github/workflows/check-ui.yml
only shared-job-workflow $'ci\nimage\nquickstart\ndemo' .github/workflows/check-image.yml
# The action that caches the Rust builds runs the parts of the jobs that use it, and ci,
# which checks how it saves.
only rust-cache-action $'ci\nrust-agent\nbaremetal\nfreertos\nthreadx\nnuttx\nlinux\nserver\nskills\npostgres\nflag-sync\nweb\nui\nconformance\nearlier-connectors\ntcp\nlinux-sample\nnuttx-sample\nbaremetal-sample\nthreadx-sample\nfreertos-sample\nrust-agent-sample\nesp-idf-sample\npoor-link\nload\nmqtt\naws-shadow\nazure-twin\nble-gateway\nble-android\nlwm2m-leshan' \
  .github/actions/rust-cache/restore/action.yml
case_ choosing-workflow "$every" .github/workflows/changed-parts.yml
only release-workflow $'ci\ncore\nload' .github/workflows/release.yml
only part-workflow $'ci\nfuzz' .github/workflows/fuzz.yml
only linked-workflow $'docs\nsite\nci' .github/workflows/site.yml
only earlier-connectors-workflow $'ci\nearlier-connectors' .github/workflows/earlier-connectors.yml
# A server test file runs only the parts that run the server's tests; the parts that build the
# server leave them out, as they do its examples and the tests' shared code.
case_ server-test $'server\npostgres' server/iof-server/tests/postgres.rs \
  server/iof-server-test-support/src/database.rs server/iof-protocol/examples/vectors.rs
# A sample's own check-paths names the parts that read it.
only sample-source 'freertos' samples/freertos/serial/src/uart_link.h
only sample-linked-file $'docs\nfreertos' samples/freertos/serial/src/main.c
only sample-of-two-parts $'threadx\nthreadx-sample' samples/threadx/serial/src/operator_key.inc
# A new sample joins the checks by its own files, with no edit under scripts/checks/: in a copy
# of the lists, its check-paths chooses its parts, for its own folder alone.
mkdir -p "$work/joins/scripts" "$work/joins/samples/new/app/src"
cp -r scripts/checks scripts/changed-parts.sh scripts/retry.sh "$work/joins/scripts/"
git -C "$work/joins" init -q
printf '# What reads this sample.\nthreadx .\ndocs ^src/main\\.c$\n' >"$work/joins/samples/new/app/check-paths"
# joins <case> <want, one part per line> <file>
joins() {
  expect "$1" "$2" "$(cd "$work/joins" && printf '%s\0' "$3" | scripts/changed-parts.sh --readers |
    tr '\0' '\n' | cut -f1 | LC_ALL=C sort)"
}
joins "any file of a new sample" threadx samples/new/app/src/other.c
joins "a file one of its patterns names" $'docs\nthreadx' samples/new/app/src/main.c
joins "its patterns stop at its folder" "" samples/new/other/src/main.c
# bad_list <case> <the check-paths line, with no newline> <text of the refusal>
bad_list() {
  local got status=0
  printf '%s' "$2" >"$work/joins/samples/new/app/check-paths"
  got="$(cd "$work/joins" && scripts/changed-parts.sh "" 2>&1)" || status=$?
  expect "$1" "2 samples/new/app/check-paths: $3" "$status $got"
}
bad_list "a sample that names no such part" 'croe .' "no part 'croe'"
bad_list "a sample with no pattern" zephyr "'zephyr' has no pattern"
# A list of patterns runs the part or the parts it concerns, and docs, which checks the lists.
edit docs-list 'docs' scripts/checks/docs/paths
edit part-list $'docs\nfuzz' scripts/checks/fuzz/paths
edit sample-list $'docs\nzephyr' samples/zephyr/lwm2m/check-paths
edit post-with-lists $'docs\nsite\nzephyr' site/blog/zephyr-feature-flags.md \
  samples/zephyr/lwm2m/check-paths scripts/checks/docs/paths
# A sample's check-paths runs the parts it names, both before and after the change.
declaration list-renames-a-part $'docs\ncore\nzephyr' 'core .' 'zephyr .'
declaration list-added $'docs\nzephyr' - $'# What reads it.\nzephyr .'
declaration list-uncommitted $'docs\ncore\nzephyr' 'core .' 'zephyr .' --worktree
declaration list-removed $'docs\nzephyr' 'zephyr .' -
# A Markdown file runs only the parts with a pattern that names it, not those that read the
# rest of its directory.
only post $'docs\nsite' site/blog/new.md
only unread-readmes 'docs' agent/ports/zephyr/README.md agent/rust/README.md \
  connectors/lwm2m-leshan/README.md connectors/tcp/README.md connectors/ble-gateway/zephyr-radio/README.md \
  samples/baremetal/serial/README.md
only packaged-rust-readme $'docs\nrust-agent' agent/rust/iof-agent/README.md \
  agent/rust/iof-agent-sys/README.md
only packaged-esp-idf-readme $'docs\nesp-idf' agent/ports/esp-idf/iof/README.md
only packaged-client-readme $'docs\nserver' server/iof-client/README.md
only packaged-suite-readme $'docs\nconformance' tests/conformance/README.md
only protocol-design $'docs\ncore' design/protocol.md
only protocol-decision $'docs\nsite' design/protocol/decisions/2026-01-01-x.md
# The docs check holds them to the server's configuration keys, so no server test runs.
only server-design $'docs' design/server.md
only server-decision $'docs\nsite' design/server/decisions/2026-01-01-x.md
only requirements-decision $'docs\nsite' requirements/iof/decisions/2026-01-01-x.md
# The skills and the MCP guide run their own tests, not the server's; a change to the server
# runs them in the server part. No test that builds anything reads a skill's other guides. The
# server's own tests read the import guide. Both guides are pages of the website.
only operator-skill $'docs\nskills' skills/iof-operator/SKILL.md
only firmware-skill $'docs\nskills' skills/iof-firmware/SKILL.md \
  skills/iof-firmware/references/zephyr.md
only firmware-reference 'docs' skills/iof-firmware/references/zephyr.md skills/README.md
only integrator-skill $'docs\nskills\nconformance\nearlier-connectors' skills/iof-integrator/SKILL.md
only mcp-guide $'docs\nsite\nserver\nskills' docs/mcp.md
only import-guide $'docs\nsite\nserver\npostgres' docs/import.md
# A file no part reads (owner `none`) runs no part alone, and only the other file's part
# beside a file of another part.
# The web UI's browser tests run for the application, the Rust code that serves it and their own
# files, and for no other change. That Rust code runs no part that only runs devices or
# connectors against the server.
case_ ui-server $'docs\nserver\npostgres\nui\nimage' \
  server/iof-server/src/ui.rs
case_ ui-module $'server\npostgres\nui\nimage' \
  server/iof-server/src/ui/browser_api.rs
only ui-tests 'ui' tests/ui/conftest.py tests/ui/requirements.txt
# The web application is no part of a device, a connector or an end-to-end test.
only web-application $'ui-reach\nverbs\nweb\nui\nimage\ndemo' web/src/main.tsx web/package-lock.json web/.node-version
case_ none-only '' .claude/settings.json .nightshift/nightshift.toml
case_ none-with-part 'protocol' .claude/hooks/x.sh scripts/test-check-schema.sh
# A name git would quote chooses its file's parts as any other: one with a character that is not
# ASCII, with a quote, a backslash, a tab or a newline, or that is not valid UTF-8. A part of a
# name after a newline is no file of its own.
odd=0
for name in é.c 'a"b.c' 'a\b.c' $'a\tb.c' $'a\nb.c' $'a\xe9.c' $'a\nsite/blog/b.c'; do
  odd=$((odd + 1))
  case_ "odd-name-$odd" "$core_parts" "agent/core/src/$name"
  # Beside a file whose name git does not quote, and before it in git's order.
  case_ "odd-name-with-part-$odd" $'protocol\nfuzz' "tests/fuzz/$name" scripts/test-check-schema.sh
done
worktree odd-names-worktree $'docs\nlwm2m-leshan\nend-to-end\nfuzz' 'docs/agents/"a".md' $'tests/fuzz/\né.c' \
  $'connectors/lwm2m-leshan/src/main/java/dev/iof/connector/leshan/\n"é".java'
# A file no pattern matches runs docs, which fails naming it, and not every part.
only unlisted-file 'docs' some/new/file
case_ unlisted-with-part $'docs\nprotocol' scripts/test-check-schema.sh some/new/file
# The spikes' code runs no part, and their write-ups, as documents, docs alone.
only spikes-moved 'docs' spikes/set-size/run.sh research/spikes/set-size/run.sh \
  research/spikes/set-size/flag-set/Cargo.toml research/spikes/set-size/README.md

# --unlisted, which the docs part runs, names each file of the working tree that no pattern
# matches, committed or not, and fails. A file `none` matches and a list of patterns need no
# pattern of their own.
git clone -q "$work/origin" "$work/unlisted"
for file in scripts/test-check-schema.sh .claude/settings.json samples/new/app/check-paths \
  some/new/file; do
  mkdir -p "$work/unlisted/$(dirname "$file")"
  echo file >"$work/unlisted/$file"
done
commit "$work/unlisted"
echo untracked >"$work/unlisted/some/untracked"
status=0
got="$(cd "$work/unlisted" && "$script" --unlisted 2>&1)" || status=$?
expect unlisted-fails 1 "$status"
expect unlisted-names $'some/new/file: no pattern matches it\nsome/untracked: no pattern matches it' \
  "$(grep ': no pattern matches it$' <<<"$got")"
grep -q 'shared-paths\.txt' <<<"$got" || expect unlisted-says-where "where a pattern belongs" "$got"
# An odd name is named too, on one line when it has a newline.
mkdir "$work/unlisted/odd"
echo file | tee "$work/unlisted/odd/é" >"$work/unlisted/odd/"$'a\nb'
got="$(cd "$work/unlisted" && "$script" --unlisted 2>&1)" || true
grep -qxF 'odd/é: no pattern matches it' <<<"$got" || expect unlisted-not-ascii "odd/é" "$got"
grep -qF "\$'odd/a\\nb': no pattern matches it" <<<"$got" || expect unlisted-newline "odd/a\\nb on a line" "$got"
rm -r "$work/unlisted/some" "$work/unlisted/odd"
status=0
got="$(cd "$work/unlisted" && "$script" --unlisted 2>&1)" || status=$?
expect unlisted-passes "0 " "$status $got"

# --readers, which scripts/check-path-edges.py runs, prints each owner of a pattern that
# matches a path read on stdin, whether the file is there or not, but no part that leaves it
# out. Of the parts, only those in `known` count.
# readers <path>...: its output for those paths, each entry quoted on a line of its own.
readers() {
  local owner path
  printf '%s\0' "$@" | "$script" --readers | while IFS=$'\t' read -r -d '' owner path; do
    [[ $owner != none && $owner != all && $known != *" $owner "* ]] || printf '%s %q\n' "$owner" "$path"
  done | LC_ALL=C sort
}
expect readers $'none .claude/new\npostgres server/iof-server/tests/new.rs\nserver server/iof-server/tests/new.rs' \
  "$(readers server/iof-server/tests/new.rs .claude/new some/new/file)"
expect readers-odd-name "$(printf 'fuzz %q\n' $'tests/fuzz/a\tb\nc.c')" "$(readers $'tests/fuzz/a\tb\nc.c')"

# --reads holds what a part's scripts read though no change to it chooses the part.
for read in 'rust-agent .release-please-manifest.json' 'ci .nightshift/check'; do
  grep -qxF "${read#* }" <<<"$("$script" --reads "${read% *}" | tr '\0' '\n')" ||
    expect "what ${read% *} reads" "${read#* }" "not there"
done

# Every file a document links to that is not a document runs the docs part, whose link
# check reads it. A directory is left out, as it goes only with the documents in it.
links="$(scripts/doc-links.py | cut -f3 | sort -u)"
while IFS= read -r target; do
  [ -f "$target" ] && [ "${target%.md}" = "$target" ] || continue
  got="$(parts "link-$(echo "$target" | tr / -)" "$target")"
  grep -qx docs <<<"$got" || expect "link to $target" "docs among the parts" "$got"
done <<<"$links"

# A push names no base commit: every part runs.
expect push "$every" "$(cd "$work/origin" && "$script" "")"

# No change: no part runs.
expect no-change "" "$(cd "$work/origin" && "$script" "$base")"

# --outputs prints what CI's first job hands the others: the parts, and the jobs that have a
# part to run (scripts/checks/<part>/job).
# output <name> <outputs>: the words of one line of them, one per line.
output() { sed -n "s/^$1=//p" <<<"$2" | tr ' ' '\n'; }
# has <case> <line> <outputs> <word>...: that line holds each word.
has() {
  local word
  for word in "${@:4}"; do
    grep -qx -- "$word" <<<"$(output "$2" "$3")" || expect "$1" "$word in $2" "$3"
  done
}
# merged <name> [<file on main>]: makes the clone <name>, checked out as CI checks out a pull
# request: the merge of its branch, `change`, into a main that has moved on since the branch
# left it, by that file if one is named.
merged() {
  local repo="$work/$1"
  git -C "$repo" checkout -q -B change
  git -C "$repo" checkout -q -B main "$base"
  if [ -n "${2:-}" ]; then
    mkdir -p "$repo/$(dirname "$2")" && echo main >"$repo/$2"
  fi
  git -C "$repo" add -A
  # Not commit's message, or with nothing changed the two branches' commits could be one.
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m main
  git -C "$repo" -c user.name=t -c user.email=t@t merge -q --no-ff -m merge change
}
# outputs_of <name> [<head>]: the outputs there for a pull request whose head is that commit,
# or the clone's `change`.
outputs_of() {
  (cd "$work/$1" && "$script" --outputs "${2-$(git rev-parse change)}" 2>"$work/said")
}
git clone -q "$work/origin" "$work/outputs"
mkdir -p "$work/outputs/site/blog" && echo post >"$work/outputs/site/blog/new.md"
commit "$work/outputs"
merged outputs
expect outputs-post $'parts=docs site\njobs=docs site' "$(outputs_of outputs)"
git -C "$work/outputs" checkout -q change
mkdir -p "$work/outputs/agent/core/src" && echo code >"$work/outputs/agent/core/src/iof.c"
commit "$work/outputs"
merged outputs
got="$(outputs_of outputs)"
has outputs-agent-core jobs "$got" docs agent-core rust-agent baremetal freertos threadx nuttx linux zephyr esp-idf esp-idf-host end-to-end fuzz site
# Release-please's release change request runs docs alone; one from a fork runs as any other.
expect outputs-release $'parts=docs\njobs=docs' \
  "$(HEAD_REF=release-please--branches--main HEAD_REPO=o/r GITHUB_REPOSITORY=o/r outputs_of outputs)"
has outputs-release-fork jobs \
  "$(HEAD_REF=release-please--branches--main HEAD_REPO=fork/r GITHUB_REPOSITORY=o/r outputs_of outputs)" agent-core
all_outputs="$(cd "$work/origin" && "$script" --outputs "")"
expect outputs-push-jobs "agent-core baremetal connectors docs end-to-end esp-idf esp-idf-host esp-idf-sample flag-sync freertos fuzz image java-connectors linux nuttx postgres rust-agent server site threadx ui zephyr" \
  "$(output jobs "$all_outputs" | LC_ALL=C sort | paste -sd' ')"
has outputs-push parts "$all_outputs" docs server zephyr quickstart
git clone -q "$work/origin" "$work/outputs-none"
commit "$work/outputs-none"
merged outputs-none
expect outputs-no-change $'parts=\njobs=' "$(outputs_of outputs-none)"

# A branch behind main runs its own parts and none of those of what main gained, and so does
# a branch that has main merged into it, and a run again of it when main has moved on since.
git clone -q "$work/origin" "$work/behind"
mkdir -p "$work/behind/site/blog" && echo post >"$work/behind/site/blog/new.md"
commit "$work/behind"
merged behind agent/core/src/iof.c
expect behind-main $'parts=docs site\njobs=docs site' "$(outputs_of behind)"
merge="$(git -C "$work/behind" rev-parse HEAD)"
git -C "$work/behind" checkout -q change
git -C "$work/behind" -c user.name=t -c user.email=t@t merge -q --no-ff -m update "$merge^1"
git -C "$work/behind" checkout -q -B main "$merge^1"
mkdir -p "$work/behind/server" && echo main >"$work/behind/server/Cargo.toml"
commit "$work/behind"
git -C "$work/behind" -c user.name=t -c user.email=t@t merge -q --no-ff -m merge change
expect behind-main-updated $'parts=docs site\njobs=docs site' "$(outputs_of behind)"
git -C "$work/behind" checkout -q --detach "$merge"
expect behind-main-run-again $'parts=docs site\njobs=docs site' "$(outputs_of behind "$(git -C "$work/behind" rev-parse "$merge^2")")"

# When the checkout is not that merge, it cannot tell what the pull request changes, so every
# part runs: a merge of another head, a head that is not there, and a checkout of the head.
expect outputs-other-head "$all_outputs" "$(outputs_of behind "$(git -C "$work/behind" rev-parse change)")"
expect outputs-other-head-said "changed-parts: HEAD is not the merge of the pull request's head" \
  "$(grep -o "^changed-parts: HEAD is not the merge of the pull request's head" "$work/said")"
expect outputs-missing-head "$all_outputs" "$(outputs_of behind 0000000000000000000000000000000000000001)"
git -C "$work/behind" checkout -q --detach "$merge^2"
expect outputs-no-merge "$all_outputs" "$(outputs_of behind "$(git -C "$work/behind" rev-parse HEAD)")"

# CI's checkout is shallow: two commits deep it has the main that was merged into, and one
# deep it is fetched. When it cannot be, every part runs.
git -C "$work/behind" branch -q merge "$merge"
git -C "$work/behind" config uploadpack.allowAnySHA1InWant true
head="$(git -C "$work/behind" rev-parse "$merge^2")"
for depth in 2 1; do
  git clone -q --depth="$depth" --branch merge "file://$work/behind" "$work/depth-$depth"
  [ "$depth" = 1 ] || git -C "$work/depth-$depth" remote remove origin
  expect "depth-$depth" $'parts=docs site\njobs=docs site' "$(outputs_of "depth-$depth" "$head")"
done
git clone -q --depth=1 --branch merge "file://$work/behind" "$work/unfetched"
git -C "$work/unfetched" remote remove origin
expect unfetched "$all_outputs" "$(outputs_of unfetched "$head")"

# A shallow clone fetches a base commit it lacks, and runs every part when origin does not
# have it either.
git -C "$work/origin" config uploadpack.allowAnySHA1InWant true
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q --allow-empty -m next
mkdir -p "$work/origin/docs/agents" && echo changed >"$work/origin/docs/agents/x.md"
git -C "$work/origin" add -A
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q -m change
git clone -q --depth=1 "file://$work/origin" "$work/shallow"
expect shallow-clone 'docs' "$(only_known "$(cd "$work/shallow" && "$script" "$base" 2>/dev/null)")"
expect unknown-base "$every" \
  "$(cd "$work/shallow" && "$script" 0000000000000000000000000000000000000001 2>/dev/null)"

# The workflows take which job runs which part from those outputs.
# job_block <job> [workflow]: that job's lines in the workflow, or in the first that has it.
job_block() {
  local files=(.github/workflows/*.yml)
  [ -z "${2:-}" ] || files=("$2")
  awk -v head="  $1:" '$0 == head { on = 1; print; next } on && /^(  )?[^ #]/ { exit } on' \
    "${files[@]}"
}
# in_job <job> <text>: the job's lines hold the text.
in_job() {
  grep -qF -- "$2" <<<"$(job_block "$1" "${3:-}")" || expect "job $1" "$2" "$(job_block "$1" "${3:-}")"
}
# check.yml only chooses the parts and calls each job's workflow, check-<job>.yml, so that a
# change to it need not run any part. Each job it has is that call and nothing else.
check=.github/workflows/check.yml
for job in $(awk '/^jobs:$/ { on = 1; next } on' "$check" | sed -nE 's/^  ([a-z0-9-]+):$/\1/p'); do
  case "$job" in
    changed | all-checks) continue ;;
    # Its own workflow, which release.yml calls too, picks no parts.
    earlier-connectors)
      want="    needs: changed
    if: contains(format(' {0} ', needs.changed.outputs.parts), ' earlier-connectors ')
    uses: ./.github/workflows/earlier-connectors.yml"
      ;;
    *)
      want="    needs: changed
    if: contains(format(' {0} ', needs.changed.outputs.jobs), ' $job ')
    uses: ./.github/workflows/check-$job.yml
    with:
      parts: \${{ needs.changed.outputs.parts }}"
      ;;
  esac
  expect "check.yml's $job job" "$want" \
    "$(job_block "$job" "$check" | sed -e '1d' -e '/^    name: /d' -e '/^ *#/d' -e '/^$/d')"
done
for workflow in .github/workflows/check-*.yml; do
  job="${workflow##*/check-}"
  job="${job%.yml}"
  expect "check.yml calls $workflow" "$job:" \
    "$(job_block "$job" "$check" | sed -n 's/^  \([a-z0-9-]*:\)$/\1/p')"
done
# Nothing else in it reaches a job: what starts it, what it may do and how All checks' step
# runs.
expect "check.yml's top level" "name: Check
on:
  pull_request:
  push:
    branches: [main]
permissions:
  contents: read
concurrency:
  group: check-\${{ github.ref }}
  cancel-in-progress: true
defaults:
  run:
    shell: bash
jobs:" "$(awk '{ print } /^jobs:$/ { exit }' "$check" | grep -vE '^(#|$)')"

# Every part names the job that runs it, or CI would pass without running it. A job of
# check.yml is in check-<job>.yml, which the part lists, so that a change to it runs the part.
for dir in scripts/checks/*/; do
  part="$(basename "$dir")"
  if [ ! -f "$dir/job" ]; then
    expect "job of $part" "a job file (scripts/checks/lib.sh)" "none"
    continue
  fi
  job="$(cat "$dir/job")"
  workflow=.github/workflows/check-$job.yml
  if [ -f "$workflow" ]; then
    given='${{ inputs.parts }}'
    grep -qx "$part" <<<"$(printf '%s\0' "$workflow" | "$script" --readers | tr '\0' '\n' | cut -f1)" ||
      expect "paths of $part" "a pattern for $workflow" "none"
  else
    workflow=
    given='${{ needs.changed.outputs.parts }}'
    in_job "$job" "contains(format(' {0} ', needs.changed.outputs.jobs), ' $job ')"
  fi
  [ -f "$dir/run" ] || continue
  # A job runs the changed parts it has with scripts/check.sh --job, or each part in a step
  # of its own, which runs only when that part changed if the job has more than one.
  if grep -qF -- "scripts/check.sh --job $job " <<<"$(job_block "$job" "$workflow")"; then
    in_job "$job" "PARTS: $given" "$workflow"
    continue
  fi
  in_job "$job" "scripts/check.sh $part" "$workflow"
  if [ "$(cat scripts/checks/*/job | grep -cx "$job")" -gt 1 ]; then
    in_job "$job" "contains(format(' {0} ', ${given:4:-3}), ' $part ')" "$workflow"
  fi
done

# A part that reads a workflow lists each action of this repository the workflow uses, and
# each one such an action uses, or a change to the action would not run the part.
# unlisted_actions: in the current directory, a line for each that is missing.
unlisted_actions() {
  local workflow file action seen queue
  for workflow in .github/workflows/*.yml; do
    queue=("$workflow") seen=" "
    while [ "${#queue[@]}" -gt 0 ]; do
      file="${queue[0]}" queue=("${queue[@]:1}")
      for action in $(sed -nE "s/^ *(- +)?uses: +[\"']?\.\/([^\"' ]+).*/\2/p" "$file" | grep -v '^\.github/workflows/'); do
        action="${action%/}"
        [[ "$seen" != *" $action "* ]] || continue
        seen+="$action "
        queue+=("$action"/action.y*ml)
        # A pattern of `all` runs every part.
        printf '%s\0' "$workflow" "$action/a-file" | scripts/changed-parts.sh --readers | tr '\0' '\n' |
          awk -F'\t' -v workflow="$workflow" -v action="$action" '
            $2 == workflow { reads[$1] } $2 != workflow { lists[$1] }
            END { if (!("all" in lists)) for (part in reads) if (!(part in lists))
              print workflow " uses " action ", which the patterns of " part " do not match" }' |
          LC_ALL=C sort
      done
    done
  done
}
expect unlisted-actions "" "$(unlisted_actions)"
# An action that a job starts to use, itself or through another action, is missed until each
# part that reads the job's workflow lists it.
mkdir -p "$work/actions/scripts"
# The actions the workflows use, ci/flag-sync's among them.
cp -r .github ci "$work/actions/"
cp -r scripts/checks scripts/changed-parts.sh scripts/retry.sh "$work/actions/scripts/"
git -C "$work/actions" init -q
mkdir "$work/actions/.github/actions/new"
echo 'runs:' >"$work/actions/.github/actions/new/action.yml"
echo '    - uses: "./.github/actions/new"' >>"$work/actions/.github/workflows/fuzz.yml"
echo '    - uses: ./.github/actions/rust-cache/restore' >>"$work/actions/.github/actions/new/action.yml"
got="$(cd "$work/actions" && unlisted_actions)"
expect new-action ".github/workflows/fuzz.yml uses .github/actions/new, which the patterns of ci do not match
.github/workflows/fuzz.yml uses .github/actions/new, which the patterns of fuzz do not match
.github/workflows/fuzz.yml uses .github/actions/rust-cache/restore, which the patterns of fuzz do not match" "$got"
for part in ci fuzz; do echo '^\.github/actions/' >>"$work/actions/scripts/checks/$part/paths"; done
expect new-action-listed "" "$(cd "$work/actions" && unlisted_actions)"

for job in fuzz site; do
  in_job "$job" "needs: changed"
done

# scripts/check.sh --job runs only the parts named that the job runs, and none when it runs
# none of them. Neither case here gets as far as running a part.
status=0
got="$(scripts/check.sh --job site docs 2>&1)" || status=$?
expect check-job-none "0 check: no part of the site job to run" "$status $got"
status=0
scripts/check.sh --job no-such-job docs >/dev/null 2>&1 || status=$?
expect check-job-unknown-job 2 "$status"
status=0
scripts/check.sh --job site no-such-part >/dev/null 2>&1 || status=$?
expect check-job-unknown-part 2 "$status"

# All checks, every job's one result, is what branch protection requires. A skipped job
# counts as passing, and a job is skipped when one it needs fails, so it needs every other
# job of the workflow, the first one included, runs whatever became of them, and fails
# unless each passed or was skipped.
workflow=.github/workflows/check.yml
others="$(sed -nE 's/^  ([a-z0-9-]+):$/\1/p' <<<"$(awk '/^jobs:$/ { on = 1; next } on' "$workflow")" |
  grep -vx all-checks | LC_ALL=C sort)"
expect all-checks-needs "$others" \
  "$(job_block all-checks "$workflow" | sed -nE 's/^    needs: \[(.*)\]$/\1/p' | tr -d ' ' | tr , '\n' | LC_ALL=C sort)"
expect all-checks-head "name: All checks
if: always()" "$(job_block all-checks "$workflow" | sed -nE 's/^    ((name|if): .*)/\1/p')"
in_job all-checks 'NEEDS: ${{ toJSON(needs) }}'
# It saves the passes each job hands it, whatever became of the jobs, and names those it took.
expect all-checks-saves $'      - if: always() && github.event_name == \'pull_request\'\n        continue-on-error: true\n        uses: ./.github/actions/check-passes/save' \
  "$(job_block all-checks "$workflow" | grep -B2 'check-passes/save')"
in_job all-checks 'REUSED: ${{ needs.changed.outputs.reused }}'
for workflow in $(grep -l 'scripts/check\.sh' .github/workflows/check-*.yml); do
  grep -A1 -x '      - if: always()' "$workflow" | grep -qx '        uses: ./.github/actions/check-passes/keep' ||
    expect "$workflow" "a step that keeps its parts' passes, always" "none"
done
workflow=.github/workflows/check.yml
# Its step's script, run as the workflow's shell runs it, with results a job can have.
script_of_all="$(job_block all-checks "$workflow" | sed -n '/^        run: |$/,/^      - / s/^          //p')"
for case in 'success skipped:0' 'skipped skipped:0' 'success failure:1' 'success cancelled:1' 'failure skipped:1'; do
  results="${case%:*}"
  needs="$(printf '"%s": {"result": "%s", "outputs": {}},' first "${results% *}" second "${results#* }")"
  status=0
  NEEDS="{${needs%,}}" bash -eo pipefail -c "$script_of_all" >/dev/null 2>&1 || status=$?
  expect "All checks when the jobs ended with $results" "${case#*:}" "$status"
done

# End to end, the shards' one result, can be required on main in their place. A skipped job
# counts as passing, so it must run when a shard has failed or was cancelled, and fail
# unless every shard passed.
expect end-to-end-result-head "name: End to end
needs: end-to-end
if: always()" \
  "$(job_block end-to-end-result | sed -nE 's/^    ((name|needs|if): .*)/\1/p')"
in_job end-to-end-result 'RESULT: ${{ needs.end-to-end.result }}'
# Its step's script, run as the workflow's shell runs it, with each result a job can have.
script_of_result="$(job_block end-to-end-result | sed -n '/^        run: |$/,$ s/^          //p')"
for result in success:0 failure:1 cancelled:1 skipped:1; do
  status=0
  RESULT="${result%:*}" bash -eo pipefail -c "$script_of_result" >/dev/null 2>&1 || status=$?
  expect "End to end when the shards ended with ${result%:*}" "${result#*:}" "$status"
done

# Each output reaches the jobs under its own name. A name lost on the way reads as empty,
# which skips every job that asks for it and leaves Check passing with nothing checked.
first=.github/workflows/changed-parts.yml
in_job changed 'HEAD: ${{ github.event.pull_request.head.sha }}'
# The merge commit and the main it was merged into; its checkout names no other commit.
in_job changed 'fetch-depth: 2'
expect "changed job's checkout" "" "$(job_block changed "$first" | grep -E '^ +ref:' || true)"
in_job changed 'id: changed'
in_job changed 'outputs="$(scripts/changed-parts.sh --outputs "$HEAD")"'
# Less those that passed on the same content (scripts/ci-passes.py).
in_job changed 'HEAD_REPO: ${{ github.event.pull_request.head.repo.full_name }}'
in_job changed 'outputs="$(scripts/ci-passes.py reuse build/check-passes/kept/passes.tsv <<<"$outputs")"'
in_job changed 'echo "$outputs" >>"$GITHUB_OUTPUT"'
expect step-to-job-outputs 'parts: ${{ steps.changed.outputs.parts }}
jobs: ${{ steps.changed.outputs.jobs }}
reused: ${{ steps.changed.outputs.reused }}' \
  "$(job_block changed "$first" | sed -nE 's/^      ((parts|jobs|reused): .*)/\1/p')"
expect job-to-workflow-outputs 'parts: ${{ jobs.changed.outputs.parts }}
jobs: ${{ jobs.changed.outputs.jobs }}
reused: ${{ jobs.changed.outputs.reused }}' \
  "$(awk '/^      [a-z]+:$/ { name = $1 } sub(/^        value: /, "") { print name, $0 }' "$first")"
for workflow in $(grep -l 'needs\.changed\.' .github/workflows/*.yml); do
  expect "changed job of $workflow" 'uses: ./.github/workflows/changed-parts.yml' \
    "$(job_block changed "$workflow" | sed -n 's/^    \(uses: .*\)/\1/p')"
done
expect outputs-read $'jobs\nparts\nreused' \
  "$(grep -ohE 'needs\.changed\.outputs\.[A-Za-z0-9_-]+' .github/workflows/*.yml |
    cut -d. -f4 | LC_ALL=C sort -u)"

# The check workflow sets an IOF_*_CHECKED_ELSEWHERE variable only for a part one of its
# jobs still runs in part, and only one that a part's run script reads.
names() { cat "$@" | grep -oE 'IOF_[A-Z_]+_CHECKED_ELSEWHERE' | sort -u; }
expect checked-elsewhere "$(names scripts/checks/*/run)" "$(names .github/workflows/check-*.yml)"

# scripts/check.sh --list names every part it runs, each with a description.
runnable="$(for part in $every; do [ ! -f "scripts/checks/$part/run" ] || echo "$part"; done)"
listed="$(scripts/check.sh --list)"
expect list "$runnable" "$(cut -f1 <<<"$listed")"
expect list-descriptions "" "$(grep -vP '^[a-z0-9-]+\t.+$' <<<"$listed" || true)"

# scripts/check.sh refuses a part it does not have.
status=0
scripts/check.sh no-such-part >/dev/null 2>&1 || status=$?
expect unknown-part 2 "$status"

if [ "$failures" -ne 0 ]; then
  echo "test-changed-parts: $failures case(s) failed" >&2
  exit 1
fi
echo "changed-parts: every case passes"
