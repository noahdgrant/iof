#!/usr/bin/env bash
# The repository's checks, in parts that each run on their own:
#
#   scripts/check.sh [part...]    run the parts named, or every part when none is named
#   scripts/check.sh --list       print every part, one per line, in the order they run
#   scripts/check.sh --changed    run the parts the work in progress affects: those
#                                 scripts/changed-parts.sh prints for the working tree
#                                 against the merge base with origin/main, or every part
#                                 when that does not resolve (what ns runs)
#
# The parts, in order: docs (documents agree: every requirement ID a document cites
# exists, every relative link resolves, the README links approved versions; with the
# agent skills, the guides' reader, the release notes' footprint table, the release tag, the release
# version of every manifest and the end-to-end test's drop loop), protocol (the protocol vectors
# match the schema), core (the C agent core has no Zephyr, its calls match the newest
# protocol design, and it builds and tests on Linux and on NuttX's simulator), rust-agent (the Rust bindings to the core and
# their Embassy example), zephyr (the Zephyr package and the agent's
# flash and RAM when a Zephyr workspace is present), esp-idf (the ESP-IDF layer's test
# app on QEMU when an ESP-IDF is present), server (the Rust code under server/
# and its dependencies' licences), conformance (the connector conformance suite),
# earlier-connectors (each release's connector tests against the current server),
# python-example (the Python example connectors), mqtt-example, ble-gateway (the BLE gateway
# connector), phone (the phone gateway library, and its example app when an Android SDK is
# present), image (the server image, the
# release archive and the install and connector guides when Docker is running), leshan
# (the Leshan connector) and end-to-end (the end-to-end tests when a Zephyr workspace is
# present). scripts/check-paths.txt lists the files each part reads, from which
# scripts/changed-parts.sh tells CI which parts a change request runs.
# IOF_CHECK_SKIP, a space-separated list of parts, leaves those parts to CI: a machine that
# runs several units at once can set it to skip its slowest parts, since each change
# request's checks run them all. CI never skips one: with CI set, the variable is an error.
# Exits 0 when every part named passes, 2 on an unknown part, and otherwise as the first
# check that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo and cddl install to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
parts=(docs protocol core rust-agent zephyr esp-idf server conformance earlier-connectors python-example mqtt-example ble-gateway phone image leshan end-to-end)
if [ "${1:-}" = --list ] && [ $# -eq 1 ]; then
  printf '%s\n' "${parts[@]}"
  exit 0
fi
if [ "${1:-}" = --changed ] && [ $# -eq 1 ]; then
  # Fuzz is a workflow of its own, not a part of this script. No parts left, as when only
  # a fuzz target changed, runs every part.
  base="$(git merge-base origin/main HEAD 2>/dev/null || true)"
  changed="$(scripts/changed-parts.sh --worktree "$base" | grep -vx fuzz || true)"
  # shellcheck disable=SC2086 # one part per word
  set -- $changed
fi
skip=(${IOF_CHECK_SKIP:-})
if [ ${#skip[@]} -gt 0 ] && [ -n "${CI:-}" ]; then
  echo "scripts/check.sh: IOF_CHECK_SKIP is set in CI, which must run every part" >&2
  exit 2
fi
for part in "$@" "${skip[@]}"; do
  known=false
  for each in "${parts[@]}"; do [ "$part" != "$each" ] || known=true; done
  if ! "$known"; then
    echo "scripts/check.sh: no part '$part'; scripts/check.sh --list prints the parts" >&2
    exit 2
  fi
done
# Every check is registered here, so .nightshift/check must run only this script.
if [ "$(cat .nightshift/check)" != "scripts/check.sh --changed" ]; then
  echo ".nightshift/check: must hold only scripts/check.sh --changed; add checks to scripts/check.sh" >&2
  exit 1
fi
# Which parts CI runs for a change request (scripts/changed-parts.sh).
scripts/test-changed-parts.sh

# Documents agree, the reader of the guides, the footprint table in the release notes, and
# the release tag and version.
check_docs() {
  python3 scripts/check-docs.py
  # Which parts IOF_CHECK_SKIP leaves to CI.
  scripts/test-check-skip.sh
  scripts/test-check-docs.sh
  # The agent skills are in the Agent Skills format, and the firmware developer's names
  # only the agent's real calls and settings (IOF-167). The server and conformance parts
  # run the other skills' evals.
  python3 scripts/check-skills.py
  scripts/test-check-skills.sh
  # How scripts/doc-links.py finds the documents and their links.
  scripts/test-doc-links.sh
  # The reader scripts/test-guides.sh follows the guides with, which needs no Docker.
  scripts/test-guide-blocks.sh
  # How the release workflow puts the agent's flash and RAM in the release notes (IOF-100).
  scripts/test-release-notes-footprint.sh
  # Which tag the release workflow releases, and whether it publishes it, for each trigger.
  scripts/test-release-tag.sh
  # Every manifest carries the release version and is one release-please bumps, so a
  # released build reports its release's version.
  scripts/test-check-release-version.sh
  # How the release workflow publishes the Rust packages to crates.io.
  scripts/test-publish-crates.sh
  # How it publishes the Leshan connector to Maven Central.
  scripts/test-publish-maven.sh
  # Which datagrams the end-to-end test must drop and which it may skip. It needs no Zephyr,
  # so it is here and not in the end-to-end part, which does.
  scripts/test-end-to-end-drops.sh
}

# The protocol vectors match the schema.
check_protocol() {
  scripts/check-schema.sh
  scripts/test-check-schema.sh
}

# The C agent core: no Zephyr in it, its calls as the newest protocol design lists
# them, then a plain build and test on Linux.
check_core() {
  scripts/test-check-core-no-zephyr.sh
  scripts/check-core-no-zephyr.sh agent/core
  scripts/test-check-core-calls.sh
  scripts/check-core-calls.sh
  build="$(mktemp -d)"
  trap 'rm -rf "$build"' EXIT
  # The agent, then the bare metal sample's signature check, a project of its own.
  for source in agent samples/baremetal/serial/test; do
    cmake -S "$source" -B "$build/$source" -DCMAKE_BUILD_TYPE=Debug
    cmake --build "$build/$source"
    CTEST_OUTPUT_ON_FAILURE=1 cmake --build "$build/$source" --target test
  done
  # The ThreadX sample's host tests, a project of their own (samples/threadx/serial/test),
  # with the zcbor the agent's build fetched.
  cmake -S samples/threadx/serial/test -B "$build/sample-threadx" -DCMAKE_BUILD_TYPE=Debug \
    -DFETCHCONTENT_SOURCE_DIR_ZCBOR="$build/agent/_deps/zcbor-src"
  cmake --build "$build/sample-threadx"
  (cd "$build/sample-threadx" && ctest --output-on-failure --no-tests=error -R '^sample_threadx_')
  # The agent on NuttX's simulator, with mbedTLS checking signatures.
  scripts/test-nuttx.sh
}

# The Rust bindings to the agent core, its own Cargo workspace on the server's toolchain:
# their tests, which need libclang for bindgen, check the bindings against the core's
# headers and run the agent on a platform written in Rust (design/rust/v1.1.md). Then the
# Embassy example and its crash test firmware, built for their board with
# arm-none-eabi-gcc, as a firmware builds the core. CI checks them in its own job, the
# Rust agent job in .github/workflows/check.yml, and the Check job does not run this
# part. Anywhere else in CI, no arm-none-eabi-gcc fails.
check_rust_agent() {
  (
    cd agent/rust
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    cargo deny --locked --config ../../server/deny.toml check licenses
  )
  if command -v arm-none-eabi-gcc >/dev/null; then
    # The example, and the crash test firmware of the hardware tests.
    for example in stm32l476-disco stm32l476-disco-crash; do
      (
        cd "agent/rust/examples/$example"
        rustup target add thumbv7em-none-eabihf
        cargo fmt --check
        cargo clippy --release --locked -- -D warnings
        cargo build --release --locked
        cargo deny --locked --config ../../../../server/deny.toml check licenses
      )
    done
  elif [ -n "${CI:-}" ]; then
    echo "arm-none-eabi-gcc is not installed, so CI would not build the Rust agent's Embassy example (see scripts/check.sh)" >&2
    exit 1
  else
    echo "Rust agent's Embassy example not built: arm-none-eabi-gcc is not installed"
  fi
}

# The Zephyr package, on native_sim, and the agent's flash and RAM on an emulated
# Cortex-M board. They need a Zephyr workspace (see
# scripts/zephyr-workspace.sh). CI checks them in its own job, the Zephyr job in
# .github/workflows/check.yml, and the Check job does not run this part. Anywhere else
# in CI, a missing workspace fails.
check_zephyr() {
  if [ -n "${ZEPHYR_BASE:-}" ]; then
    scripts/check-zephyr.sh
    # The agent's flash and RAM, which the release workflow publishes (IOF-100).
    scripts/test-footprint.sh
  elif [ -n "${CI:-}" ]; then
    echo "ZEPHYR_BASE is not set, so CI would not check the Zephyr package (see scripts/check.sh)" >&2
    exit 1
  else
    echo "Zephyr package not checked: ZEPHYR_BASE is not set (see scripts/zephyr-workspace.sh)"
  fi
}

# The ESP-IDF layer, built as a component into a test app for the ESP32 and run on QEMU
# (IOF-61); its host test is in the core part. It needs an ESP-IDF (IDF_PATH) with its
# tools installed. CI checks it in its own job, the ESP-IDF job in .github/workflows/check.yml,
# and the Check job does not run this part. Anywhere else in CI, a missing ESP-IDF fails.
check_esp_idf() {
  scripts/test-check-esp-idf.sh
  if [ -n "${IDF_PATH:-}" ]; then
    scripts/check-esp-idf.sh
  elif [ -n "${CI:-}" ]; then
    echo "IDF_PATH is not set, so CI would not check the ESP-IDF layer (see scripts/check.sh)" >&2
    exit 1
  else
    echo "ESP-IDF layer not run on QEMU: IDF_PATH is not set"
  fi
}

# The server, the protocol crate, the client crate (package iof-client) and the `iof` tool
# (package iof-cli).
check_server() {
  (
    cd server
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    # Every dependency's licence is one server/deny.toml allows (IOF-55).
    cargo deny --locked check licenses
    # Each package would publish to crates.io as scripts/publish-crates.sh publishes it,
    # built from what it would upload. Cargo stands in a local copy for a package of the
    # workspace crates.io does not have at this version yet.
    # The script first removes the unpacked and built copies an earlier run left of the
    # workspace crates, which share one version between releases.
    ../scripts/publish-dry-run.sh .
  )
  scripts/test-publish-dry-run.sh
  scripts/test-check-licences.sh
}

# The connector conformance suite, its own Cargo workspace on the same toolchain. Its tests
# build iof-server from server/ and run the suite against its stub connector and against
# a connector written from docs/connector.md and the Python example connector (IOF-46),
# which need python3.
check_conformance() {
  (
    cd connectors/conformance
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
    cargo deny --locked --config ../../server/deny.toml check licenses
    # It would publish to crates.io, built from what it would upload. Its tests'
    # iof-protocol is another workspace's, which crates.io may not have at this version
    # until the release publishes it first, so the server's copy stands in.
    cargo package --locked --allow-dirty --config 'patch.crates-io.iof-protocol.path="../../server/iof-protocol"'
  )
}

# Each release's connector tests against the current server (IOF-110), the script's own
# test, and a check that the tests it runs use the server it names. CI runs the script in
# its own job, the Earlier connectors job in .github/workflows/check.yml, whose checkout
# has the tags, so the Check job sets IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE.
check_earlier_connectors() {
  scripts/test-check-earlier-connectors.sh
  scripts/test-conformance-server-program.sh
  if [ -n "${IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE:-}" ]; then
    echo "Earlier connectors checked by: $IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE"
  else
    scripts/check-earlier-connectors.sh
  fi
}

# The Python example connectors' own tests, the TCP line protocol's and the serial link's,
# against a fake IoF. The conformance suite's tests above run them against iof-server.
check_python_example() {
  (cd connectors/python-example && python3 -m unittest)
  (cd connectors/serial-example && python3 -m unittest)
}

# The MQTT example connector, its own Cargo workspace on the same toolchain. Its test that
# runs the conformance suite against it (IOF-82), and its test of its side of the broker,
# start a Mosquitto broker in Docker, so they run when Docker is running and always in CI,
# where the Check job has Docker.
check_mqtt_example() {
  (
    cd connectors/mqtt-example
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
    cargo deny --locked --config ../../server/deny.toml check licenses
    if docker info >/dev/null 2>&1; then
      cargo test --locked --test conformance --test device_server -- --ignored
    elif [ -n "${CI:-}" ]; then
      echo "Docker is not running, so CI would not run the MQTT example connector's Docker tests (see scripts/check.sh)" >&2
      exit 1
    else
      echo "MQTT example connector's Docker tests not run: Docker is not running"
    fi
  )
}

# The BLE gateway connector, its own Cargo workspace on the same toolchain. Its test that
# runs the conformance suite against it (IOF-82) needs no radio and no Docker. Its BlueZ
# radio is a feature that needs libdbus, so that is built and linted when pkg-config finds
# it, and always in CI, where the Check job installs it.
check_ble_gateway() {
  (
    cd connectors/ble-gateway
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
    cargo deny --locked --config ../../server/deny.toml check licenses
    if pkg-config --exists dbus-1 2>/dev/null; then
      cargo clippy --all-targets --locked --features bluez -- -D warnings
      cargo deny --locked --config ../../server/deny.toml --all-features check licenses
    elif [ -n "${CI:-}" ]; then
      echo "libdbus is not installed, so CI would not build the BLE gateway's BlueZ radio (see scripts/check.sh)" >&2
      exit 1
    else
      echo "BLE gateway's BlueZ radio not built: libdbus is not installed"
    fi
  )
}

# The phone gateway library, with Leshan's Maven wrapper and JDK, which connectors/phone links
# to. Its tests run it against emulated GATT peers, with no phone, and through the
# conformance suite against iof-server (IOF-82). Then its Android binding and example app,
# built into an APK when ANDROID_HOME names an Android SDK, and always in CI, where the
# Check job's runner has one.
check_phone() {
  (
    cd connectors/phone
    check_jdk connectors/phone
    ../../scripts/fetch-maven.sh .
    ./mvnw --batch-mode --no-transfer-progress verify
    if [ -n "${ANDROID_HOME:-}" ]; then
      example/build-apk.sh
    elif [ -n "${CI:-}" ]; then
      echo "ANDROID_HOME is not set, so CI would not build the phone gateway's Android code (see scripts/check.sh)" >&2
      exit 1
    else
      echo "Phone gateway's Android binding and example app not built: ANDROID_HOME is not set"
    fi
  )
}

# The server image, built from the Dockerfile and run as an operator runs it, the
# release archive scripts/release-build.sh packs from the same build, and the install and
# connector guides, followed on a clean machine with that archive. They need
# Docker. CI checks them in its own job, the Image job in .github/workflows/check.yml, and
# the Check job does not run this part. Anywhere else in CI, no Docker fails.
check_image() {
  if docker info >/dev/null 2>&1; then
    scripts/check-image.sh
    scripts/test-release-build.sh
    scripts/test-guides.sh
  elif [ -n "${CI:-}" ]; then
    echo "Docker is not running, so CI would not check the server image (see scripts/check.sh)" >&2
    exit 1
  else
    echo "Server image not checked: Docker is not running"
  fi
}

# check_jdk <directory>: in that directory, the JDK that JAVA_HOME or PATH names is the release
# its .java-version pins.
check_jdk() {
  local want java have
  want="$(sed 's/+.*//' .java-version)"
  java="${JAVA_HOME:+$JAVA_HOME/bin/}java"
  have="$("$java" -XshowSettings:properties -version 2>&1 | sed -n 's/^ *java\.version = //p')"
  case "$have" in
    "$want" | "$want".*) ;;
    *)
      echo "$1: the JDK is ${have:-missing} ($java), but .java-version pins $want" >&2
      exit 1
      ;;
  esac
}

# The reference connector for Leshan, with the Maven its wrapper pins, on the JDK release
# connectors/leshan/.java-version names. CI installs that Temurin build; here, the JDK that
# JAVA_HOME or PATH names (the one the wrapper runs) must be the same release, from any vendor.
# The wrapper's download of Maven is tried again when the network drops it
# (scripts/fetch-maven.sh), and Maven's of dependencies as connectors/leshan/.mvn/maven.config sets.
check_leshan() {
  scripts/test-fetch-maven.sh
  (
    cd connectors/leshan
    check_jdk connectors/leshan
    ../../scripts/fetch-maven.sh .
    ./mvnw --batch-mode --no-transfer-progress verify
    # The release profile (sources, javadoc, signing) is what a release publishes; build it with
    # signing skipped, so a javadoc or pom break shows here and not after the release is tagged.
    version="$(./mvnw --batch-mode --quiet -DforceStdout help:evaluate -Dexpression=project.version)"
    ./mvnw --batch-mode --no-transfer-progress -P release -Dgpg.skip=true -DskipTests clean verify
    for jar in "" -sources -javadoc; do
      [ -s "target/iof-connector-leshan-$version$jar.jar" ] || {
        echo "connectors/leshan: the release profile built no target/iof-connector-leshan-$version$jar.jar" >&2
        exit 1
      }
    done
  )
}

# The end-to-end tests: the agent on native_sim, the Leshan connector and the server, on
# LwM2M 1.0 and 1.1, dropping each message in turn (IOF-47, IOF-49); then the agent, the
# BLE gateway and the server, with a simulated gateway board (IOF-82, IOF-83); then the
# BLE device and the Zephyr gateway over BabbleSim's simulated radio (IOF-142, IOF-143);
# then the serial example, dropping and damaging each frame in turn (IOF-82, IOF-83); and
# then the agent, Mosquitto, the MQTT example connector and the server, on MQTT 3.1.1 and 5
# (IOF-62, IOF-137), when mosquitto is on PATH or Docker is running. They need a Zephyr
# workspace as the Zephyr package does. CI runs them in their own job, the End to end job in
# .github/workflows/check.yml, and the Check job does not run this part. Anywhere else in
# CI, a missing workspace or broker fails.
check_end_to_end() {
  if [ -n "${ZEPHYR_BASE:-}" ]; then
    scripts/test-end-to-end.sh
    scripts/test-ble-end-to-end.sh
    scripts/test-ble-radio.sh
    # The serial example's transport and connector, over an emulated link (IOF-82, IOF-83).
    scripts/test-end-to-end-serial.sh
    if command -v mosquitto >/dev/null || docker info >/dev/null 2>&1; then
      scripts/test-end-to-end-mqtt.sh
    elif [ -n "${CI:-}" ]; then
      echo "Neither mosquitto nor Docker is there, so CI would not run the MQTT end-to-end test (see scripts/check.sh)" >&2
      exit 1
    else
      echo "MQTT end-to-end test not run: neither mosquitto nor Docker is there"
    fi
  elif [ -n "${CI:-}" ]; then
    echo "ZEPHYR_BASE is not set, so CI would not run the end-to-end test (see scripts/check.sh)" >&2
    exit 1
  else
    echo "End-to-end test not run: ZEPHYR_BASE is not set (see scripts/zephyr-workspace.sh)"
  fi
}

if [ $# -eq 0 ]; then set -- "${parts[@]}"; fi
for part in "$@"; do
  if [[ " ${skip[*]} " == *" $part "* ]]; then
    echo "$part: left to CI (IOF_CHECK_SKIP)"
    continue
  fi
  "check_${part//-/_}"
done
