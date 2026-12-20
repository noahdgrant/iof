#!/usr/bin/env bash
# Tests when scripts/check.sh runs a part again that has passed on this machine: in a scratch
# repository with parts that only count their runs, a part is not run again while nothing that
# decides its result has changed (scripts/part-fingerprint.sh), in another checkout either,
# and is run again after a change to anything that does; a pass that failed, left work out,
# raced a change or ran in CI is not recorded; and --fresh runs it regardless.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
# As on a developer's machine, whatever this run's settings are.
unset CI IOF_CHECK_SKIP IOF_CHECK_RUNNING IOF_CHECK_NOT_KEPT IOF_TEST_POSTGRES
export XDG_CACHE_HOME="$work/cache"
passes="$XDG_CACHE_HOME/iof/check-passes"

repo="$work/repo"
mkdir -p "$repo/scripts/checks" "$repo/.nightshift"
cp "$here"/scripts/{check,changed-parts,part-fingerprint,retry}.sh "$here/scripts/network-retries.env" "$repo/scripts/"
cp "$here/scripts/checks/lib.sh" "$repo/scripts/checks/"
cp "$here/.nightshift/check" "$repo/.nightshift/"
cd "$repo"
# What check.sh runs before any part.
printf '#!/bin/sh\n' | tee scripts/test-changed-parts.sh scripts/check-old-words.sh scripts/check-package-boundaries.py \
  >scripts/check-ci-installs.py
chmod +x scripts/test-changed-parts.sh scripts/check-old-words.sh scripts/check-ci-installs.py \
  scripts/check-package-boundaries.py
printf 'all ^shared$\nall ^scripts/checks/lib\\.sh$\nnone ^\\.\nnone ^scripts/\n' >scripts/checks/shared-paths.txt
printf '/.check.log\n/.check.lock\n' >.gitignore

# declare_part <name> <pattern>...: a part that adds a line to $work/runs when it runs.
declare_part() {
  local dir="scripts/checks/$1"
  mkdir "$dir"
  echo "A part of a test" >"$dir/description"
  echo "Run it." >"$dir/how-to-run.md"
  echo 1 >"$dir/order"
  echo docs >"$dir/job"
  printf '. scripts/checks/lib.sh\necho %s >>"%s"\n' "$1" "$work/runs" >"$dir/run"
  shift
  printf '%s\n' "$@" >"$dir/paths"
}
declare_part app '!^app/test/' '^app/'
echo '^app/test/read$' >scripts/checks/app/reads
echo "cat '$work/state'" >scripts/checks/app/state
echo one >"$work/state"
declare_part docs '^docs/'
mkdir -p app/test docs samples/os/one
echo one | tee app/file app/gone app/README.md app/test/read app/test/unread docs/file shared samples/os/one/file >/dev/null
echo 'app ^file$' >samples/os/one/check-paths
git init -q
commit() { git add -A && git -c user.name=t -c user.email=t@t commit -q -m "$1"; }
commit base
git update-ref refs/remotes/origin/main HEAD

fail() {
  echo "FAIL $1; the run said:" >&2
  cat "$work/out" >&2
  failures=$((failures + 1))
}
# check <argument>...: runs check.sh, its exit code in code, and the parts that ran in ran.
check() {
  : >"$work/runs"
  code=0
  scripts/check.sh "$@" >"$work/out" 2>&1 || code=$?
  ran="$(tr '\n' ' ' <"$work/runs")"
}
# reruns <case> and skips <case>: whether the app part runs now. One that ran has passed, so
# that the next case starts from a pass.
reruns() {
  check app
  [ "$code" = 0 ] && [ "$ran" = "app " ] && grep -qx "check: app: passed" "$work/out" ||
    fail "$1: the part must run again"
}
skips() {
  check app
  [ "$code" = 0 ] && [ -z "$ran" ] && grep -qx "check: app: unchanged since it passed" "$work/out" ||
    fail "$1: the part must not run again"
}

reruns "a part that has not passed"
skips "a part that passed"

# What decides the result.
echo two >app/file
reruns "a file it reads, changed"
commit file
skips "the same content, committed"
echo one >app/untracked
reruns "an untracked file it reads, added"
commit untracked
skips "the untracked file, committed"
git rm -q --cached app/untracked
echo two >app/untracked
reruns "an untracked file it reads, changed"
rm app/gone
reruns "a file it reads, deleted"
chmod +x app/file
reruns "a file it reads, made executable"
ln -s file app/link
reruns "a link, added"
ln -sfn README.md app/link
reruns "a link to another file"
echo two >app/README.md
reruns "a Markdown file, which its pattern does not name"
echo two >app/test/read
reruns "a file that only its reads file names"
echo two >samples/os/one/file
reruns "a file that a sample's check-paths names"
echo '# more' >>scripts/checks/app/run
reruns "its run script"
echo two >shared
reruns "a file that runs every part"
echo '# more' >>scripts/part-fingerprint.sh
reruns "how the fingerprint is made"
echo two >"$work/state"
reruns "what its state script prints"
export IOF_SETTING=one
reruns "a variable a part can read"
export IOF_CHECK_SKIP=docs
skips "a variable that says only which parts run"
unset IOF_SETTING IOF_CHECK_SKIP
skips "the variables as they were"

# What does not.
echo two >docs/file
echo two >app/test/unread
echo two >elsewhere
skips "files it does not read"

# Another checkout, at another path, with the same content.
commit all
git clone -q "$repo" "$work/other"
cd "$work/other"
skips "a pass in another checkout"
echo three >app/file
reruns "another checkout's own change"
cd "$repo"
skips "the first checkout, after the other's change"
cp "$work/other/app/file" app/file
skips "the other checkout's change, made here too"

# --fresh runs the part, wherever it stands, and records its pass.
for arguments in "--fresh app" "app --fresh" "--fresh --changed"; do
  # shellcheck disable=SC2086 # separate arguments
  check $arguments
  [ "$code" = 0 ] && [[ " $ran" == *" app "* ]] || fail "check.sh $arguments must run the part"
done
rm -r "$passes"
check --fresh app
skips "a pass of --fresh"
check --changed
check --changed
[ "$code" = 0 ] && [ -z "$ran" ] && grep -qx "check: app: unchanged since it passed" "$work/out" ||
  fail "--changed must not run the parts again"

# Passes that are not recorded.
cp scripts/checks/app/run "$work/run"
# not_recorded <case> <exit code> <line the run must hold>: the part runs, and runs again.
not_recorded() {
  local _
  for _ in 1 2; do
    check app
    [ "$code" = "$2" ] && [ "$ran" = "app " ] && grep -qxF "$3" "$work/out" ||
      fail "$1: the part must run each time, exit $2 and say '$3'"
  done
  cp "$work/run" scripts/checks/app/run
}
echo 'exit 4' >>scripts/checks/app/run
not_recorded "a failure" 4 "check: app: failed (exit 4)"
echo 'pass_not_kept "half of it not run: no tool"' >>scripts/checks/app/run
not_recorded "a part that left work out" 0 "check: app: runs again next time: half of it not run: no tool"
# A change of its own each time, or the second run would find the first one's made.
echo 'echo "$RANDOM$RANDOM" >>app/file' >>scripts/checks/app/run
not_recorded "a change while it ran" 0 "check: app: runs again next time: what it reads changed while it ran"
mv scripts/checks/app/state "$work/state-script"
echo 'exit 1' >scripts/checks/app/state
not_recorded "a part whose state is not known" 0 \
  "check: app: runs again next time: scripts/part-fingerprint.sh cannot tell what decides it"
mv "$work/state-script" scripts/checks/app/state
export IOF_TEST_POSTGRES=postgres://127.0.0.1
not_recorded "a database server of the user's" 0 \
  "check: app: runs again next time: scripts/part-fingerprint.sh cannot tell what decides it"
unset IOF_TEST_POSTGRES
reruns "the part as it was"
skips "the part as it was, again"

# A pass too old to count is not used, and the next one recorded removes it.
find "$passes" -type f -exec touch -d '8 days ago' {} +
reruns "a pass too old to count"
[ "$(find "$passes" -type f | wc -l)" = 1 ] || fail "passes too old to count must be removed"

# CI neither reads nor writes them.
before="$(find "$passes" -type f -printf '%f %T@\n')"
CI=true check app
[ "$code" = 0 ] && [ "$ran" = "app " ] && ! grep -q -e unchanged -e "next time" "$work/out" ||
  fail "CI must run a part that passed, and say nothing of passes"
[ "$(find "$passes" -type f -printf '%f %T@\n')" = "$before" ] || fail "CI must leave the passes alone"
rm -r "$passes"
CI=true check app
[ "$ran" = "app " ] && [ ! -e "$passes" ] || fail "CI must record no pass"

# A cache that cannot be written leaves the check as it was.
echo >"$work/file"
XDG_CACHE_HOME="$work/file" check app
[ "$code" = 0 ] && grep -q "could not be recorded" "$work/out" || fail "with no cache folder the check must pass"

[ "$failures" = 0 ] || { echo "test-check-unchanged: $failures case(s) failed" >&2; exit 1; }
echo "check unchanged: every case passes"
