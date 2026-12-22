#!/usr/bin/env bash
# Tests scripts/check-earlier-connectors.sh in a throwaway repository, with a fake cargo
# and a fake docker on PATH. The fake `cargo test` passes or fails as the release's
# workspace says: with no release it passes and says so; it builds the server into
# server/target whatever CARGO_TARGET_DIR says; it runs every release's workspaces
# against that server, the Docker one only with Docker, and a moved one from where the
# release has it; it names each release that fails, a release without a workspace
# included; a workspace a release's own list does not name is not run for it; and in CI
# without Docker it fails.
set -euo pipefail
# What a case here leaves out, the part does not (pass_not_kept in scripts/checks/lib.sh).
unset IOF_CHECK_NOT_KEPT
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "test-check-earlier-connectors: $1" >&2; exit 1; }

repo="$work/repo"
# cargo build fails unless its target directory is the repository's server/target.
# cargo test, run in a release's workspace, logs where it ran and its arguments, and fails
# unless IOF_CONFORMANCE_SERVER_PROGRAM runs the current server and the workspace says pass.
mkdir "$work/bin"
cat >"$work/bin/cargo" <<'SH'
#!/usr/bin/env bash
case "$1" in
  build) [[ " $* " == *" --target-dir $REPO/server/target "* ]] ;;
  test)
    echo "${PWD#*/release-} $*" >>"$WORK/log"
    # The program is the script's wrapper, which runs the current server.
    grep -qxF "exec \"$REPO/server/target/debug/iof-server\" \"\$@\"" \
      "${IOF_CONFORMANCE_SERVER_PROGRAM:-/dev/null}" &&
      [ "$(cat outcome)" = pass ] ;;
  *) exit 1 ;;
esac
SH
# shellcheck disable=SC2016 # expands when the fake docker runs
printf '#!/bin/sh\n[ -n "$FAKE_DOCKER_RUNNING" ]\n' >"$work/bin/docker"
chmod +x "$work/bin/cargo" "$work/bin/docker"

git init -q "$repo"
commit() { git -C "$repo" -c user.name=test -c user.email=test@example.invalid commit -q --allow-empty -m "$1"; }
mkdir -p "$repo/scripts/checks"
cp scripts/checks/lib.sh "$repo/scripts/checks/"
cp scripts/check-earlier-connectors.sh "$repo/scripts/"
# The releases' list: the suite and the MQTT connector, each with where it was before.
cat >"$repo/scripts/conformance-workspaces.sh" <<'SH'
conformance_workspaces=(
  "tests/conformance|connectors/conformance -"
  "connectors/mqtt|connectors/mqtt-example docker --test conformance -- --ignored"
)
SH
git -C "$repo" add scripts
commit start

run() { # run <docker running: yes or empty> <CI>: the script, its output in $work/out, $work/err
  status=0
  rm -f "$work/log"
  (cd "$repo" && PATH="$work/bin:$PATH" CARGO_HOME="$work/cargo-home" \
    CARGO_TARGET_DIR="$work/elsewhere" WORK="$work" REPO="$repo" \
    FAKE_DOCKER_RUNNING="$1" CI="$2" \
    scripts/check-earlier-connectors.sh >"$work/out" 2>"$work/err") || status=$?
}
verdicts() { grep -E '^(pass|fail) ' "$work/out" || true; }

# No release yet: it passes, and says there is nothing to run.
run yes ""
[ "$status" = 0 ] || fail "with no release it exited $status: $(cat "$work/err")"
grep -qx "No release yet, so there are no earlier connector tests to run" "$work/out" ||
  fail "with no release it printed: $(cat "$work/out")"

# release <tag> <conformance: pass, fail or none> <MQTT connector: pass or fail> [the
# suite's directory, tests/conformance when not given] [the MQTT connector's directory,
# connectors/mqtt when not given]
release() {
  rm -rf "$repo/connectors" "$repo/tests"
  mkdir -p "$repo/${5:-connectors/mqtt}"
  echo "$3" >"$repo/${5:-connectors/mqtt}/outcome"
  if [ "$2" != none ]; then
    mkdir -p "$repo/${4:-tests/conformance}"
    echo "$2" >"$repo/${4:-tests/conformance}/outcome"
  fi
  git -C "$repo" add -A .
  commit "$1"
  git -C "$repo" tag "$1"
}
release v0.1.0 pass pass connectors/conformance connectors/mqtt-example
release v0.2.0 fail pass connectors/conformance connectors/mqtt-example
release v0.3.0 none pass
release v0.10.0 pass fail
release v0.11.0 pass pass
# The current tree fails, so a pass shows each release ran from its own tree.
echo fail >"$repo/tests/conformance/outcome"
echo fail >"$repo/connectors/mqtt/outcome"
# A workspace added since, which no release names, and none has.
sed -i 's|^)$|  "connectors/later docker --test conformance -- --ignored"\n)|' "$repo/scripts/conformance-workspaces.sh"

# With Docker: each release's workspaces run, and every broken release is named.
run yes ""
[ "$status" = 1 ] || fail "with broken releases it exited $status, not 1: $(cat "$work/err")"
expected="$(printf '%s\n' 'pass v0.1.0' 'fail v0.2.0' 'fail v0.3.0' 'fail v0.10.0' 'pass v0.11.0')"
[ "$(verdicts)" = "$expected" ] || fail "with Docker the verdicts were:
$(verdicts)"
grep -qx "Releases whose connector tests fail against the current server: v0.2.0 v0.3.0 v0.10.0" "$work/err" ||
  fail "the failure did not name v0.2.0, v0.3.0 and v0.10.0: $(cat "$work/err")"
grep -qx "1/connectors/mqtt-example test --locked --test conformance -- --ignored" "$work/log" ||
  fail "v0.1.0's MQTT connector did not run from where that release has it: $(cat "$work/log")"
grep -qx "5/connectors/mqtt test --locked --test conformance -- --ignored" "$work/log" ||
  fail "v0.11.0's MQTT connector did not run from connectors/mqtt: $(cat "$work/log")"
grep -qx "1/connectors/conformance test --locked" "$work/log" ||
  fail "v0.1.0's suite did not run from where that release has it: $(cat "$work/log")"
grep -qx "5/tests/conformance test --locked" "$work/log" ||
  fail "v0.11.0's suite did not run from tests/conformance: $(cat "$work/log")"
grep -qx "connectors/later not run: v0.11.0 came before it" "$work/out" ||
  fail "it did not say the workspace added since v0.11.0 was not run for it: $(cat "$work/out")"
! grep -q connectors/later "$work/log" || fail "a workspace no release names ran"

# Without Docker, outside CI: the Docker workspace is skipped, so v0.10.0 passes.
run "" ""
[ "$status" = 1 ] || fail "without Docker it exited $status, not 1"
expected="$(printf '%s\n' 'pass v0.1.0' 'fail v0.2.0' 'fail v0.3.0' 'pass v0.10.0' 'pass v0.11.0')"
[ "$(verdicts)" = "$expected" ] || fail "without Docker the verdicts were:
$(verdicts)"
grep -qx "connectors/mqtt-example not run: Docker is not running" "$work/out" ||
  fail "without Docker it did not say v0.1.0's MQTT connector was skipped"
grep -qx "connectors/mqtt not run: Docker is not running" "$work/out" ||
  fail "without Docker it did not say v0.11.0's MQTT connector was skipped"
! grep -q connectors/mqtt "$work/log" || fail "without Docker the MQTT connector ran"

# Without Docker in CI: it fails before running any release.
run "" true
[ "$status" = 1 ] || fail "in CI without Docker it exited $status, not 1"
grep -q "Docker is not running" "$work/err" || fail "in CI without Docker it printed: $(cat "$work/err")"
[ -z "$(verdicts)" ] || fail "in CI without Docker it ran releases"

# Every release passing passes.
git -C "$repo" tag -d v0.2.0 v0.3.0 v0.10.0 >/dev/null
run yes ""
[ "$status" = 0 ] || fail "with every release passing it exited $status: $(cat "$work/err")"

echo "check-earlier-connectors: passes with no release, names each release that fails"
