#!/usr/bin/env bash
# Runs each release's connector tests against the current server (IOF-110): builds
# iof-server from server/, then, for every v* tag, takes the tag's tree and, in each
# workspace scripts/conformance-workspaces.sh lists, runs its tests with
# IOF_CONFORMANCE_SERVER_PROGRAM naming that server. Those tests run the conformance
# suite against the release's stub connector and its test connectors. A workspace whose
# run needs Docker runs when Docker is running; without it, CI fails and elsewhere it is
# skipped. Prints `pass <tag>` or `fail <tag>` for each, and exits 1 naming every
# release that fails. With no release yet there is nothing to run, and it passes. It
# needs the tags, so a CI checkout must fetch them.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo installs to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
. scripts/conformance-workspaces.sh
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh

tags="$(git tag --list 'v*' --sort=version:refname)"
if [ -z "$tags" ]; then
  pass_not_kept "No release yet, so there are no earlier connector tests to run"
  exit 0
fi

docker=yes
if ! docker info >/dev/null 2>&1; then
  if [ -n "${CI:-}" ]; then
    echo "Docker is not running, so CI would not run the releases' Docker tests (see scripts/check-earlier-connectors.sh)" >&2
    exit 1
  fi
  docker=
fi

# Its own target directory, whatever CARGO_TARGET_DIR says, so the path below is the
# server just built.
cargo build --locked --bin iof-server --manifest-path server/Cargo.toml \
  --target-dir "$PWD/server/target"
server="$PWD/server/target/debug/iof-server"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# One target directory for every release, so dependencies they share build once.
export CARGO_TARGET_DIR="$work/target"

# release <tag> <tree>: unpacks the tag into the tree and runs its workspaces' tests
# against the current server, each from the first of its directories the tree has. Fails
# when any step fails, including a missing workspace.
release() {
  git archive "$1" | tar -x -C "$2" || return 1
  local entry dirs dir place needs args image
  for entry in "${conformance_workspaces[@]}"; do
    read -r dirs needs args <<<"$entry"
    dir=${dirs%%|*}
    for place in ${dirs//|/ }; do
      if [ -d "$2/$place" ]; then
        dir=$place
        break
      fi
    done
    if [ "$needs" = docker ] && [ -z "$docker" ]; then
      pass_not_kept "$dir not run: Docker is not running"
      continue
    fi
    # The images its tests run, by digest, pulled first, where a registry's bad moment is
    # tried again (scripts/retry.sh); the tests' docker run tries nothing again.
    if [ "$needs" = docker ]; then
      for image in $(grep -rhoE '[a-z0-9._/-]+@sha256:[0-9a-f]{64}' "$2/$dir/tests" 2>/dev/null | sort -u); do
        scripts/retry.sh docker pull -q "$image" >/dev/null || return 1
      done
    fi
    # shellcheck disable=SC2086 # args are separate words
    (cd "$2/$dir" && IOF_CONFORMANCE_SERVER_PROGRAM="$server" cargo test --locked $args) ||
      return 1
  done
}

broken=()
n=0
while IFS= read -r tag; do
  n=$((n + 1))
  mkdir "$work/release-$n"
  echo "Release $tag: its connector tests against the current server"
  if release "$tag" "$work/release-$n"; then
    echo "pass $tag"
  else
    echo "fail $tag"
    broken+=("$tag")
  fi
done <<<"$tags"

if [ "${#broken[@]}" -gt 0 ]; then
  echo "Releases whose connector tests fail against the current server: ${broken[*]}" >&2
  exit 1
fi
