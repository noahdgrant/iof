#!/usr/bin/env bash
# Runs each release's connector tests against the current server (IOF-110): builds
# iof-server from server/, then, for every v* tag, takes the tag's tree and, in each
# workspace scripts/conformance-workspaces.sh lists, runs its tests with
# IOF_CONFORMANCE_SERVER_PROGRAM naming that server. Those tests run the conformance
# suite against the release's stub connector and its test connectors. A workspace whose
# run needs Docker runs when Docker is running; without it, CI fails and elsewhere it is
# skipped. Prints `pass <tag>` or `fail <tag>` for each, and exits 1 naming every
# release that fails. What it builds stays in build/earlier-connectors: a release's sources
# never change, so a later run, and in CI one with main's cache, builds none of it again.
# With no release yet there is nothing to run, and it passes. It
# needs the tags, so a CI checkout must fetch them.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo installs to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
. scripts/conformance-workspaces.sh

tags="$(git tag --list 'v*' --sort=version:refname)"
if [ -z "$tags" ]; then
  echo "No release yet, so there are no earlier connector tests to run"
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
built="$PWD/server/target/debug/iof-server"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A release's tests write the configuration they serve with, which lacks the keys a later
# server requires. They run the server through this, which adds to the file each such key
# it lacks: database_wait_ms, a third of the request timeout, at its top, before any table;
# and on PostgreSQL [postgres] connections, 2, and stop_notice_seconds, 0, beside its
# url_file.
server="$work/iof-server"
cat >"$server" <<EOF
#!/usr/bin/env bash
set -euo pipefail
config="\${2:-}"
if [ -f "\$config" ] && ! grep -q '^database_wait_ms' "\$config"; then
  seconds="\$(sed -n 's/^request_timeout_seconds *= *\([0-9]*\).*/\1/p' "\$config")"
  { printf 'database_wait_ms = %s\n' "\$(( \${seconds:-3} * 1000 / 3 ))"; cat "\$config"; } >"\$config.new"
  # Written over, so the file keeps its permissions.
  cat "\$config.new" >"\$config"
  rm "\$config.new"
fi
if [ -f "\$config" ] && grep -q '^\(postgres\.\)\?url_file' "\$config" \\
  && ! grep -q '^\(postgres\.\)\?connections' "\$config"; then
  sed 's/^\(\(postgres\.\)\?\)url_file\( *=.*\)\$/&\\n\1connections = 2/' "\$config" >"\$config.new"
  cat "\$config.new" >"\$config"
  rm "\$config.new"
fi
if [ -f "\$config" ] && grep -q '^\(postgres\.\)\?url_file' "\$config" \\
  && ! grep -q '^\(postgres\.\)\?stop_notice_seconds' "\$config"; then
  sed 's/^\(\(postgres\.\)\?\)url_file\( *=.*\)\$/&\\n\1stop_notice_seconds = 0/' "\$config" >"\$config.new"
  cat "\$config.new" >"\$config"
  rm "\$config.new"
fi
exec "$built" "\$@"
EOF
chmod +x "$server"
# One target directory for every release, so dependencies they share build once. cargo builds
# a release again when its folder has another path or its files other times: git archive
# gives each the time of the release's commit.
kept="$PWD/build/earlier-connectors"
export CARGO_TARGET_DIR="$kept/target"

# release <tag> <tree>: unpacks the tag into the tree and runs its workspaces' tests
# against the current server, each from the first of its directories the tree has. A
# workspace the release's own scripts/conformance-workspaces.sh names under none of its
# directories came after the release, and is not run. Fails when any step fails,
# including a missing workspace the release names.
release() {
  git archive "$1" | tar -x -C "$2" || return 1
  local entry dirs dir place needs args image named source
  # shellcheck disable=SC2016 # expands in the inner shell
  named="$(bash -c '. "$1" && for entry in "${conformance_workspaces[@]}"; do
    dirs=${entry%% *}; printf "%s\n" ${dirs//|/ }; done' _ "$2/scripts/conformance-workspaces.sh")" ||
    return 1
  for entry in "${conformance_workspaces[@]}"; do
    read -r dirs needs args <<<"$entry"
    dir=${dirs%%|*}
    if ! grep -qxF -f <(printf '%s\n' "${dirs//|/$'\n'}") <<<"$named"; then
      echo "$dir not run: $1 came before it"
      continue
    fi
    for place in ${dirs//|/ }; do
      if [ -d "$2/$place" ]; then
        dir=$place
        break
      fi
    done
    if [ "$needs" = docker ] && [ -z "$docker" ]; then
      echo "$dir not run: Docker is not running"
      continue
    fi
    # The images its tests run, by digest, pulled first, where a registry's bad moment is
    # tried again (scripts/retry.sh); the tests' docker run tries nothing again. They are
    # named in its tests, or in its sources and those of the packages it takes by path, such
    # as the MQTT connector's test support.
    if [ "$needs" = docker ]; then
      for image in $(for source in "$2/$dir/tests" "$2/$dir/src" $(sed -n \
        's|^[^#]*path *= *"\([^"]*\)".*|'"$2/$dir"'/\1/src|p' "$2/$dir/Cargo.toml" 2>/dev/null); do
        grep -rhoE '[a-z0-9._/-]+@sha256:[0-9a-f]{64}' "$source" 2>/dev/null || true
      done | sort -u); do
        scripts/retry.sh docker pull -q "$image" >/dev/null || return 1
      done
    fi
    # shellcheck disable=SC2086 # args are separate words
    (cd "$2/$dir" && IOF_CONFORMANCE_SERVER_PROGRAM="$server" cargo test --locked $args) ||
      return 1
  done
}

broken=()
while IFS= read -r tag; do
  tree="$kept/release-$tag"
  rm -rf "$tree"
  mkdir -p "$tree"
  echo "Release $tag: its connector tests against the current server"
  if release "$tag" "$tree"; then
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
