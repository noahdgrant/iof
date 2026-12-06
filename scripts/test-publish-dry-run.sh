#!/usr/bin/env bash
# Tests scripts/publish-dry-run.sh on a two-crate workspace and a CARGO_HOME of its own:
# after one run, a method one crate exports and the other uses changes, and the second
# run must compile the changed source, not the copy the first run unpacked.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/publish-dry-run.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export CARGO_HOME="$work/cargo-home"
mkdir -p "$CARGO_HOME" "$work/ws/lib/src" "$work/ws/app/src"
cat >"$work/ws/Cargo.toml" <<'T'
[workspace]
members = ["lib", "app"]
resolver = "2"
T
cat >"$work/ws/lib/Cargo.toml" <<'T'
[package]
name = "fresh-lib"
version = "0.1.0"
edition = "2021"
description = "test"
license = "Apache-2.0"
T
cat >"$work/ws/app/Cargo.toml" <<'T'
[package]
name = "fresh-app"
version = "0.1.0"
edition = "2021"
description = "test"
license = "Apache-2.0"
[dependencies]
fresh-lib = { path = "../lib", version = "0.1.0" }
T
echo 'pub fn old_name() {}' >"$work/ws/lib/src/lib.rs"
echo 'fn main() { fresh_lib::old_name(); }' >"$work/ws/app/src/main.rs"
(cd "$work/ws" && cargo generate-lockfile --offline >/dev/null 2>&1)

if ! "$script" "$work/ws" >"$work/first" 2>&1; then
  cat "$work/first" >&2
  echo "publish-dry-run: the first run failed" >&2
  exit 1
fi
echo 'pub fn new_name() {}' >"$work/ws/lib/src/lib.rs"
echo 'fn main() { fresh_lib::new_name(); }' >"$work/ws/app/src/main.rs"
if ! "$script" "$work/ws" >"$work/second" 2>&1; then
  cat "$work/second" >&2
  echo "publish-dry-run: the second run built against the first run's source" >&2
  exit 1
fi

# Checkouts share one CARGO_HOME, so a run holds a lock there from before it removes the
# unpacked copies until it ends. Hold the lock here: the run must wait, leaving a marker
# in an unpacked copy alone, and clean up only once the lock is released.
marker="$CARGO_HOME/registry/src/index-test/fresh-lib-0.1.0/marker"
mkdir -p "$(dirname "$marker")"
touch "$marker"
exec 9>"$CARGO_HOME/.iof-publish-dry-run.lock"
flock 9
"$script" "$work/ws" >"$work/third" 2>&1 &
pid=$!
# Wait on the event: the run's `flock` child exists once it is blocked on the lock.
until pgrep -P "$pid" -x flock >/dev/null; do
  if ! kill -0 "$pid" 2>/dev/null; then
    cat "$work/third" >&2
    echo "publish-dry-run: the run did not wait for the lock" >&2
    exit 1
  fi
done
if [ ! -e "$marker" ]; then
  echo "publish-dry-run: the run removed an unpacked copy without the lock" >&2
  exit 1
fi
flock -u 9
if ! wait "$pid"; then
  cat "$work/third" >&2
  echo "publish-dry-run: the run failed after the lock was released" >&2
  exit 1
fi
if [ -e "$marker" ]; then
  echo "publish-dry-run: the run left the stale unpacked copy" >&2
  exit 1
fi
