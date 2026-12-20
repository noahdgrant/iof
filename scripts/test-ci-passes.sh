#!/usr/bin/env bash
# Tests scripts/ci-passes.py, by which CI does not run a part again on a pull request that has
# passed on the same content, and what scripts/check.sh hands it: in a scratch repository with
# parts of its own, a part that passed is left out, and its job with it, until something it
# reads changes, and runs whenever that cannot be told, the record is old or from another image,
# a shard is missing, or every part is asked for; and only a part that passed and did all its
# work leaves a record.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
unset IOF_CHECK_SKIP IOF_CHECK_RUNNING IOF_CHECK_NOT_KEPT IOF_CHECK_SHARD
export CI=true GITHUB_RUN_ID=7 GITHUB_RUN_ATTEMPT=1 GITHUB_EVENT_NAME=pull_request
export GITHUB_REPOSITORY=o/r HEAD_REPO=o/r ImageOS=os ImageVersion=1.0 IOF_CONTAINER_MARK="$work/container"

mkdir -p "$work/repo/scripts/checks" "$work/repo/.nightshift"
cd "$work/repo"
cp "$here"/scripts/{check,changed-parts,retry}.sh "$here"/scripts/{ci-passes.py,network-retries.env} scripts/
cp "$here/scripts/checks/lib.sh" scripts/checks/
cp "$here/.nightshift/check" .nightshift/
printf '#!/bin/sh\n' | tee scripts/test-changed-parts.sh scripts/check-old-words.sh scripts/check-package-boundaries.py \
  >scripts/check-ci-installs.py
chmod +x scripts/test-changed-parts.sh scripts/check-old-words.sh scripts/check-ci-installs.py \
  scripts/check-package-boundaries.py
printf 'all ^shared$\nnone ^\\.\nnone ^scripts/\n' >scripts/checks/shared-paths.txt
printf '/build/\n/.check.*\n' >.gitignore
# declare_part <name> <job>: a part that reads the folder of its name.
declare_part() {
  local dir="scripts/checks/$1"
  mkdir "$dir" "$1"
  echo "A part of a test" | tee "$dir/description" >"$dir/how-to-run.md"
  echo 1 >"$dir/order"
  echo "$2" >"$dir/job"
  echo '. scripts/checks/lib.sh' >"$dir/run"
  echo "^$1/" >"$dir/paths"
  echo one >"$1/file"
}
declare_part a one
declare_part b one
declare_part c two
echo one | tee shared >other
git init -q
commit() { git add -A && git -c user.name=t -c user.email=t@t commit -q -m "$1"; }
commit base

new=build/check-passes/new.tsv
# expect <case> <want> <got>
expect() {
  [ "$2" = "$3" ] || {
    printf 'FAIL %s: want\n%s\ngot\n%s\n' "$1" "$2" "$3"
    failures=$((failures + 1))
  }
}
# runs <case> <parts> [<jobs>]: the parts, and the jobs, that run of a, b and c.
runs() {
  local got
  got="$(printf 'parts=a b c\njobs=one two\n' | scripts/ci-passes.py reuse "$work/records")"
  expect "$1: parts" "parts=$2" "$(grep '^parts=' <<<"$got")"
  [ $# -lt 3 ] || expect "$1: jobs" "jobs=$3" "$(grep '^jobs=' <<<"$got")"
}
# pass <part>...: runs the parts as a job does, and keeps what it recorded.
pass() {
  scripts/check.sh "$@" >"$work/out" 2>&1 || true
  cat "$new" >>"$work/records" 2>/dev/null || true
  rm -rf build
}

runs "no record" "a b c" "one two"
pass a
runs "one part of a job" "b c" "one two"
pass b
runs "every part of a job" "c" "two"
expect "the runs are named" $'reused<<END_OF_REUSED\na: passed on the same content in run 7\nb: passed on the same content in run 7\nEND_OF_REUSED' \
  "$(printf 'parts=a b\njobs=one\n' | scripts/ci-passes.py reuse "$work/records" | tail -n +3)"
expect "no part left" $'parts=\njobs=' \
  "$(printf 'parts=a b\njobs=one\n' | scripts/ci-passes.py reuse "$work/records" | head -n 2)"
expect "no part chosen" $'parts=\njobs=\nreused<<END_OF_REUSED\nEND_OF_REUSED' \
  "$(printf 'parts=\njobs=\n' | scripts/ci-passes.py reuse "$work/records")"

# What changes a fingerprint, and what does not.
# change <case> <parts that run> <command>...: after the command and a commit, then undoes it.
change() {
  local name=$1 want=$2
  shift 2
  "$@"
  commit "$name"
  runs "$name" "$want"
  git reset -q --hard HEAD~1
}
write() { echo two >"$1"; }
change "a file no part reads" "c" write other
change "a file of one part" "a c" write a/file
change "a file added" "a c" write $'a/\né'
change "a file made executable" "a c" chmod +x a/file
change "a file of every part" "a b c" write shared
change "the part's own files" "a c" write scripts/checks/a/job
change "a file removed" "a c" git rm -q a/file
git -c user.name=t -c user.email=t@t commit -q --allow-empty -m rebased
runs "another commit of the same content" "c"

# A state that the checkout does not show.
echo 'echo state' >scripts/checks/c/state
commit state
pass c
runs "a part with a state" "c"
echo 'The image has it.' >scripts/checks/c/state-in-ci
commit state-in-ci
pass c
runs "a part whose state CI covers" ""

# When every part runs.
GITHUB_EVENT_NAME=push runs "a push" "a b c" "one two"
HEAD_REPO=fork/r runs "a pull request from a fork" "a b c"
HEAD_REPO='' runs "a fork that is gone" "a b c"
GITHUB_RUN_ATTEMPT=2 runs "every job run again" "a b c"
ImageVersion=1.1 runs "another image" "a b c"
ImageVersion='' runs "an image that does not say" "a b c"
touch "$IOF_CONTAINER_MARK"
runs "a pass outside a container, in one" "a b c"
cp "$work/records" "$work/all"
: >"$work/records"
pass a
rm "$IOF_CONTAINER_MARK"
runs "a pass in a container, outside" "b c"
# aged <days>: the records, that much older.
aged() { awk -F'\t' -v OFS='\t' -v by="$(($1 * 86400000))" '{ $6 -= by } 1' "$work/all" >"$work/records"; }
aged 6
runs "a pass of six days ago" ""
aged 8
runs "a pass of eight days ago" "a b c"
expect "as long as on a machine" "$(sed -n 's/^pass_days=//p' scripts/check.sh)" "$(sed -n 's/^DAYS = //p' scripts/ci-passes.py)"
printf 'a\tnot a record\n\xff\n' >"$work/records"
runs "lines that are no record" "a b c"

# The newest result decides: a part that failed or was stopped on the same content has not passed,
# on that image and shard, until it passes again.
: >"$work/records"
pass a b
cp scripts/checks/a/run "$work/run"
echo '[ -n "${GOOD:-}" ] || exit 4' >>scripts/checks/a/run
runs "a pass" "c"
pass a
runs "a failure after a pass" "a c"
ImageVersion=1.1 pass b
GOOD=1 pass a
runs "a pass after a failure" "c"
echo 'kill -9 $PPID' >>scripts/checks/a/run
GOOD=1 pass a
runs "a part that was stopped" "a c"
cp "$work/run" scripts/checks/a/run
pass a
scripts/ci-passes.py merge "$work/merged" "$work/records"
cp "$work/merged" "$work/records"
runs "a pass again, merged" "c"
sort -r "$work/records" -o "$work/records"
runs "the records in another order" "c"
ImageVersion=1.1 pass a
echo 'exit 4' >>scripts/checks/a/run
ImageVersion=1.1 pass a
runs "a failure on another image" "c"
ImageVersion=1.1 runs "a failure on this image" "a c"
git checkout -q scripts/checks/a/run

# A part of a matrix counts once each shard has passed.
: >"$work/records"
IOF_CHECK_SHARD=0/2 pass a
runs "one shard of two" "a b c"
IOF_CHECK_SHARD=0/2 pass a
runs "the same shard again" "a b c"
GITHUB_RUN_ID=8 IOF_CHECK_SHARD=1/2 pass a
runs "both shards" "b c"
expect "both shards' runs" "a: passed on the same content in run 7, 8" \
  "$(printf 'parts=a\njobs=one\n' | scripts/ci-passes.py reuse "$work/records" | grep '^a:')"

# merge keeps each record once, the newest, and none too old to count.
aged 8
cat "$work/all" "$work/all" >>"$work/records"
sed 's/7$/9/' "$work/all" | awk -F'\t' -v OFS='\t' '$7 == "passed" { $6 += 5; print }' >"$work/later"
scripts/ci-passes.py merge "$work/new/merged" "$work/records" "$work/none" "$work/later"
expect "merged" "$(sort -u "$work/later")" "$(sort "$work/new/merged")"

# What leaves no record.
# no_record <case> <line of a's run script> <text check.sh says>
no_record() {
  : >"$work/records"
  echo "$2" >>scripts/checks/a/run
  pass a
  ! grep -q passed "$work/records" && grep -qF -- "$3" "$work/out" ||
    { echo "FAIL $1: want no record and '$3'; check.sh said:"; cat "$work/out"; failures=$((failures + 1)); }
  git checkout -q scripts/checks/a/run
}
no_record "a part that failed" 'exit 4' "check: a: failed (exit 4)"
no_record "a part that left work out" 'pass_not_kept "no tool"' "check: a: no record of its pass is kept: no tool"
ImageVersion='' no_record "an image that does not say" ':' "what decides it cannot be told"
( export GITHUB_EVENT_NAME=push; : >"$work/records"; pass a; [ ! -s "$work/records" ] ) ||
  { echo "FAIL a push must leave no record"; failures=$((failures + 1)); }
( unset GITHUB_RUN_ID; : >"$work/records"; pass a; [ ! -s "$work/records" ] ) ||
  { echo "FAIL a machine's own run must leave no record"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "test-ci-passes: $failures case(s) failed" >&2
  exit 1
fi
echo "ci-passes: every case passes"
