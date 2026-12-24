#!/usr/bin/env bash
# Runs the tests of the server workspace: against SQLite, or against PostgreSQL when
# IOF_TEST_POSTGRES names a server. The server-tests and postgres parts share it.
#
#   scripts/test-server.sh
#
# IOF_CHECK_SHARD=<n>/<of> runs the n-th share of the tests with cargo-nextest, which deals
# them out one by one, so no list says which test is where. The first share runs the
# documentation's tests too, which nextest leaves out. Unset, cargo test runs them all.
#
# Always the whole workspace: choosing packages with -p or --exclude can resolve other
# features for shared crates and build them all again.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)/server"
# Each test has a database of its own, and those that try every role against every route copy
# it hundreds of times, which waits on the disk each time: the files go in memory where there
# is a place there.
if [ -d /dev/shm ] && [ -w /dev/shm ]; then
  TMPDIR="$(mktemp -d /dev/shm/iof-server.XXXXXX)"
  export TMPDIR
  trap 'rm -rf "$TMPDIR"' EXIT
fi
if [ -z "${IOF_CHECK_SHARD:-}" ]; then
  cargo test --workspace --locked --no-fail-fast
  exit
fi
if ! [[ $IOF_CHECK_SHARD =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || ((BASH_REMATCH[1] > BASH_REMATCH[2])); then
  echo "scripts/test-server.sh: IOF_CHECK_SHARD must be <n>/<of>, such as 2/4, not '$IOF_CHECK_SHARD'" >&2
  exit 2
fi
cargo nextest run --workspace --locked --no-fail-fast --partition "slice:$IOF_CHECK_SHARD"
if [ "${BASH_REMATCH[1]}" = 1 ]; then cargo test --workspace --locked --doc; fi
