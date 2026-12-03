#!/usr/bin/env bash
# Checks that the documents agree with each other (every requirement ID that a document
# cites exists, and every relative link resolves), that the protocol vectors match the
# schema, then builds and tests the C agent core, the Zephyr package when a Zephyr
# workspace is present, and the Rust code under server/.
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

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'documents agree: {len(known)} requirements, {len(documents)} documents')
PY
scripts/check-schema.sh
scripts/test-check-schema.sh

# The C agent core: no Zephyr in it, then a plain build and test on Linux.
scripts/test-check-core-no-zephyr.sh
scripts/check-core-no-zephyr.sh agent/core
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT
cmake -S agent -B "$build" -DCMAKE_BUILD_TYPE=Debug
cmake --build "$build"
CTEST_OUTPUT_ON_FAILURE=1 cmake --build "$build" --target test

# The Zephyr package, on native_sim. It needs a Zephyr workspace (see
# scripts/zephyr-workspace.sh). CI checks it in its own job, the Zephyr job in
# .github/workflows/check.yml, so the Check job sets IOF_ZEPHYR_CHECKED_ELSEWHERE.
# Anywhere else in CI, a missing workspace fails.
if [ -n "${ZEPHYR_BASE:-}" ]; then
  scripts/check-zephyr.sh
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
)
