#!/usr/bin/env bash
# Checks that the documents agree with each other (every requirement ID that a document
# cites exists, every relative link resolves, and the README links approved versions), that the protocol vectors match the
# schema, that the agent core's calls match the newest protocol design, then builds and
# tests the C agent core, the Zephyr package when a Zephyr
# workspace is present, the Rust code under server/ and its dependencies' licences, the
# connector conformance suite, the Leshan connector, the Python example connector, the
# MQTT example connector, each release's connector tests against the current server, the
# end-to-end test when a Zephyr workspace is present, and the
# server image, the release archive and the install and connector guides when Docker is
# running.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo and cddl install to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# Every check is registered here, so .nightshift/check must run only this script.
if [ "$(cat .nightshift/check)" != "scripts/check.sh" ]; then
  echo ".nightshift/check: must hold only scripts/check.sh; add checks to scripts/check.sh" >&2
  exit 1
fi
python3 - <<'PY'
import pathlib, re, sys

root = pathlib.Path('.')
requirements = (root / 'requirements/iof/v1.md').read_text()
known = set(re.findall(r'^\| (IOF-\d+) \|', requirements, re.M))
problems = []

documents = [p for p in root.rglob('*.md') if not any(part.startswith('.') for part in p.parts)]
for path in sorted(documents):
    text = path.read_text()
    if path.parts[0] in ('design', 'requirements'):
        for cited in sorted(set(re.findall(r'IOF-\d+', text))):
            if cited not in known:
                problems.append(f'{path}: cites {cited}, which requirements v1 does not define')
    for target in re.findall(r'\]\(([^)\s]+)\)', text):
        if re.match(r'^(https?:|mailto:|#)', target):
            continue
        if not (path.parent / target.split('#')[0]).exists():
            problems.append(f'{path}: link to {target} does not resolve')

# The README links the approved version of each design and of the requirements.
for target in re.findall(r'\]\(((?:design|requirements)/[^)\s#]+)', (root / 'README.md').read_text()):
    if (root / target).exists() and not re.search(r'^\| Status \| Approved \|$', (root / target).read_text(), re.M):
        problems.append(f'README.md: links {target}, whose Status is not Approved')

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'documents agree: {len(known)} requirements, {len(documents)} documents')
PY
scripts/check-schema.sh
scripts/test-check-schema.sh
# The reader scripts/test-guides.sh follows the guides with, which needs no Docker.
scripts/test-guide-blocks.sh
# How the release workflow puts the agent's flash and RAM in the release notes (IOF-100).
scripts/test-release-notes-footprint.sh
# Which tag the release workflow releases, and whether it publishes it, for each trigger.
scripts/test-release-tag.sh
# Every manifest carries the release version and is one release-please bumps, so a
# released build reports its release's version.
scripts/test-check-release-version.sh

# The C agent core: no Zephyr in it, its calls as the newest protocol design lists
# them, then a plain build and test on Linux.
scripts/test-check-core-no-zephyr.sh
scripts/check-core-no-zephyr.sh agent/core
scripts/test-check-core-calls.sh
scripts/check-core-calls.sh
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT
cmake -S agent -B "$build" -DCMAKE_BUILD_TYPE=Debug
cmake --build "$build"
CTEST_OUTPUT_ON_FAILURE=1 cmake --build "$build" --target test

# The Zephyr package, on native_sim, and the agent's flash and RAM on an emulated
# Cortex-M board. They need a Zephyr workspace (see
# scripts/zephyr-workspace.sh). CI checks them in its own job, the Zephyr job in
# .github/workflows/check.yml, so the Check job sets IOF_ZEPHYR_CHECKED_ELSEWHERE.
# Anywhere else in CI, a missing workspace fails.
if [ -n "${ZEPHYR_BASE:-}" ]; then
  scripts/check-zephyr.sh
  # The agent's flash and RAM, which the release workflow publishes (IOF-100).
  scripts/test-footprint.sh
elif [ -n "${IOF_ZEPHYR_CHECKED_ELSEWHERE:-}" ]; then
  echo "Zephyr package checked by: $IOF_ZEPHYR_CHECKED_ELSEWHERE"
elif [ -n "${CI:-}" ]; then
  echo "ZEPHYR_BASE is not set, so CI would not check the Zephyr package (see scripts/check.sh)" >&2
  exit 1
else
  echo "Zephyr package not checked: ZEPHYR_BASE is not set (see scripts/zephyr-workspace.sh)"
fi

# The server, the protocol crate and the `iof` tool.
(
  cd server
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
  # Every dependency's licence is one server/deny.toml allows (IOF-55).
  cargo deny --locked check licenses
)
scripts/test-check-licences.sh

# The connector conformance suite, its own Cargo workspace on the same toolchain. Its tests
# build iof-server from server/ and run the suite against its stub connector and against
# a connector written from docs/connector.md and the Python example connector (IOF-46),
# which need python3.
(
  cd connectors/conformance
  cargo fmt --check
  cargo clippy --all-targets --locked -- -D warnings
  cargo test --locked
  cargo deny --locked --config ../../server/deny.toml check licenses
)

# Each release's connector tests against the current server (IOF-110), the script's own
# test, and a check that the tests it runs use the server it names. CI runs the script in
# its own job, the Earlier connectors job in .github/workflows/check.yml, whose checkout
# has the tags, so the Check job sets IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE.
scripts/test-check-earlier-connectors.sh
scripts/test-conformance-server-program.sh
if [ -n "${IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE:-}" ]; then
  echo "Earlier connectors checked by: $IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE"
else
  scripts/check-earlier-connectors.sh
fi

# The Python example connector's own tests, against a fake IoF. The conformance suite's
# tests above run it against iof-server.
(cd connectors/python-example && python3 -m unittest)

# The MQTT example connector, its own Cargo workspace on the same toolchain. Its test that
# runs the conformance suite against it (IOF-82), and its test of its side of the broker,
# start a Mosquitto broker in Docker, so they run when Docker is running and always in CI,
# where the Check job has Docker.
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

# The server image, built from the Dockerfile and run as an operator runs it, the
# release archive scripts/release-build.sh packs from the same build, and the install and
# connector guides, followed on a clean machine with that archive. They need
# Docker. CI checks them in its own job, the Image job in .github/workflows/check.yml, so
# the Check job sets IOF_IMAGE_CHECKED_ELSEWHERE. Anywhere else in CI, no Docker fails.
if [ -n "${IOF_IMAGE_CHECKED_ELSEWHERE:-}" ]; then
  echo "Server image checked by: $IOF_IMAGE_CHECKED_ELSEWHERE"
elif docker info >/dev/null 2>&1; then
  scripts/check-image.sh
  scripts/test-release-build.sh
  scripts/test-guides.sh
elif [ -n "${CI:-}" ]; then
  echo "Docker is not running, so CI would not check the server image (see scripts/check.sh)" >&2
  exit 1
else
  echo "Server image not checked: Docker is not running"
fi

# The reference connector for Leshan, with the Maven its wrapper pins, on the JDK release
# connectors/leshan/.java-version names. CI installs that Temurin build; here, the JDK that
# JAVA_HOME or PATH names (the one the wrapper runs) must be the same release, from any vendor.
(
  cd connectors/leshan
  want="$(sed 's/+.*//' .java-version)"
  java="${JAVA_HOME:+$JAVA_HOME/bin/}java"
  have="$("$java" -XshowSettings:properties -version 2>&1 | sed -n 's/^ *java\.version = //p')"
  case "$have" in
    "$want" | "$want".*) ;;
    *)
      echo "connectors/leshan: the JDK is ${have:-missing} ($java), but .java-version pins $want" >&2
      exit 1
      ;;
  esac
  ./mvnw --batch-mode --no-transfer-progress verify
)

# The end-to-end test: the agent on native_sim, the Leshan connector and the server, on
# LwM2M 1.0 and 1.1, dropping each message in turn (IOF-47, IOF-49). It needs a Zephyr
# workspace as the Zephyr package does. CI runs it in its own job, the End to end job in
# .github/workflows/check.yml, so the Check job sets IOF_END_TO_END_CHECKED_ELSEWHERE.
# Anywhere else in CI, a missing workspace fails.
if [ -n "${ZEPHYR_BASE:-}" ]; then
  scripts/test-end-to-end.sh
elif [ -n "${IOF_END_TO_END_CHECKED_ELSEWHERE:-}" ]; then
  echo "End-to-end test run by: $IOF_END_TO_END_CHECKED_ELSEWHERE"
elif [ -n "${CI:-}" ]; then
  echo "ZEPHYR_BASE is not set, so CI would not run the end-to-end test (see scripts/check.sh)" >&2
  exit 1
else
  echo "End-to-end test not run: ZEPHYR_BASE is not set (see scripts/zephyr-workspace.sh)"
fi
