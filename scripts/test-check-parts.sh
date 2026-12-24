#!/usr/bin/env bash
# Tests that a part of the checks declares itself (scripts/checks/lib.sh): in a scratch copy
# of the repository, adding only a part's directory is enough for scripts/check.sh --list,
# scripts/check.sh <part>, --job and --quick to pick it up, and a directory that declares a
# part badly is refused. With such parts it also tests how scripts/check.sh runs them: the
# log, the progress lines and one run at a time. Then, that CI runs every part.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
# The copy's checks are run as on a developer's machine, whatever this run's settings are.
unset CI IOF_CHECK_SKIP

# check <case> <want exit code> <text the output must contain> <command...>
check() {
  local name=$1 want=$2 text=$3 out code=0
  shift 3
  out=$("$@" 2>&1) || code=$?
  if [ "$code" != "$want" ] || [[ "$out" != *"$text"* ]]; then
    echo "FAIL $name: exit $code (want $want, with '$text'), output:"
    echo "$out" | tail -8
    failures=$((failures + 1))
  fi
}

copy="$work/copy"
mkdir "$copy"
# Every file of the working tree that git does not ignore, but not one deleted from it.
git ls-files -z --cached --others --exclude-standard |
  while IFS= read -r -d '' file; do [ ! -e "$file" ] && [ ! -L "$file" ] || printf '%s\0' "$file"; done |
  tar --null --files-from=- -cf - | tar -xf - -C "$copy"
cd "$copy"
git init -q
commit() { git add -A && git -c user.name=t -c user.email=t@t commit -q -m "$1"; }
commit base

# declare_part <name> <order>: the directory a new part is added with, and nothing else.
declare_part() {
  mkdir "scripts/checks/$1"
  echo "echo the $1 part ran" >"scripts/checks/$1/run"
  echo "A part added by a test" >"scripts/checks/$1/description"
  echo "$2" >"scripts/checks/$1/order"
  echo "Run it: scripts/check.sh $1" >"scripts/checks/$1/how-to-run.md"
  echo docs >"scripts/checks/$1/job"
}
declare_part scratch 150
commit scratch
added="$(git rev-parse HEAD)"

check "--list prints the part in its place" 0 $'\nscratch\tA part added by a test\nprotocol\t' scripts/check.sh --list
check "the part runs by name" 0 "the scratch part ran" scripts/check.sh scratch
check "the part can be left to CI" 0 "scratch: left to CI" env IOF_CHECK_SKIP=scratch scripts/check.sh scratch

# fail <case>: counts a failure that check does not.
fail() {
  echo "FAIL $1"
  failures=$((failures + 1))
}
log="$(git rev-parse --show-toplevel)/.check.log"
# logged <case> <line the log must hold>
logged() { grep -qxF "$2" "$log" || fail "$1: no line '$2' in the log"; }

check "a run says where its log is" 0 "check: log: $log" scripts/check.sh scratch
logged "the log" "check: scratch: started"
logged "the log" "the scratch part ran"
logged "the log" "check: scratch: passed"
logged "the log" "check: passed"
check "a skipped part has a progress line" 0 "check: scratch: left to CI" env IOF_CHECK_SKIP=scratch scripts/check.sh scratch

echo 'set -e; false; echo not reached' >scripts/checks/scratch/run
check "a failing part ends the run with its exit code" 1 "check: scratch: failed (exit 1)" scripts/check.sh scratch protocol
logged "a failing part" "check: failed (exit 1)"
! grep -q -e "not reached" -e "check: protocol" "$log" || fail "a failing part: the run went on"
echo 'echo to stderr >&2; exit 7' >scripts/checks/scratch/run
check "a part's own exit code is kept" 7 "check: failed (exit 7)" scripts/check.sh scratch
logged "stderr" "to stderr"

echo 'scripts/check.sh --list >/dev/null && IOF_CHECK_SKIP=scratch scripts/check.sh scratch' >scripts/checks/scratch/run
check "a part can run check.sh" 0 "check: passed" scripts/check.sh scratch

# A part that says it is running, then waits to be let go. The timeouts only stop a broken
# test from hanging.
mkfifo "$work/up" "$work/go"
echo "echo >'$work/up'; read -r _ <'$work/go'; echo let go" >scripts/checks/scratch/run
running() { timeout 60 cat "$work/up" >/dev/null; }
let_go() { timeout 60 bash -c 'echo >"$1"' _ "$work/go"; }
refusal="a check is already running in this workspace"

scripts/check.sh scratch >"$work/first" 2>&1 &
first=$!
running
check "a second run is refused" 3 "$refusal" timeout 60 scripts/check.sh scratch
check "--list still works during a run" 0 scratch scripts/check.sh --list
logged "a refused run leaves the log alone" "check: scratch: started"
let_go
wait "$first" || fail "the first run passes after a second was refused"
logged "the first run's log" "let go"

# Killing check.sh alone leaves its part running, which still counts.
scripts/check.sh scratch >"$work/killed" 2>&1 &
first=$!
running
kill -9 "$first"
wait "$first" 2>/dev/null || true
check "a killed run's part still counts" 3 "$refusal" timeout 60 scripts/check.sh scratch
exec 8<>"$work/go"
echo >&8
# The lock is free once the orphaned part has ended.
timeout 60 flock .check.lock true || fail "a killed run's lock is freed when its part ends"
exec 8>&-

echo "sleep 60 >/dev/null 2>&1 & echo \$! >'$work/left'" >scripts/checks/scratch/run
check "a part may leave a process behind" 0 "check: passed" scripts/check.sh scratch
check "which does not hold the next run up" 0 "check: passed" scripts/check.sh scratch
kill "$(cat "$work/left")"
git checkout -q scripts

# --job runs the parts of a job, and .nightshift/check those of the quick ones.
for part in $(scripts/check.sh --list | cut -f1); do
  echo "echo the $part part ran" >"scripts/checks/$part/run"
done
check "--job runs it" 0 "the scratch part ran" scripts/check.sh --job docs
check "--job runs its job's alone" 0 $'the web part ran\ncheck: web: passed\ncheck: passed' scripts/check.sh --job web
check "a job of no part is refused" 2 "no part names the job 'nope'" scripts/check.sh --job nope
check "--quick runs it" 0 "the scratch part ran" bash .nightshift/check
check "--quick runs the server's tests" 0 "the server-tests part ran" scripts/check.sh --quick
if scripts/check.sh --quick | grep -q 'the zephyr part ran'; then fail "--quick runs a slow job"; fi
git checkout -q scripts

# Every part runs in CI: a workflow that check.yml calls runs its job.
for run in scripts/checks/*/run; do
  job="$(cat "$(dirname "$run")/job")"
  if workflow="$(grep -lE "scripts/check\.sh --job $job\$" .github/workflows/check-*.yml)"; then
    grep -qF "uses: ./$workflow" .github/workflows/check.yml || fail "check.yml does not call $workflow"
  else
    fail "$run: no workflow runs scripts/check.sh --job $job"
  fi
done

# A part with no run script belongs to another workflow, not to check.sh.
declare_part elsewhere 160
rm scripts/checks/elsewhere/run
commit elsewhere
check "a part with no run is not check.sh's" 2 "no part 'elsewhere'" scripts/check.sh elsewhere
if scripts/check.sh --list | grep -q '^elsewhere'; then
  echo "FAIL a part with no run is not listed"
  failures=$((failures + 1))
fi

# bad <case> <text of the refusal> <command that spoils the declaration>
bad() {
  git reset -q --hard "$added"
  (cd scripts/checks/scratch && eval "$3")
  check "$1: check.sh refuses it" 2 "$2" scripts/check.sh --list
}
bad no-job "scripts/checks/scratch: no job file" "rm job"
bad no-description "scripts/checks/scratch: no description file" "rm description"
bad empty-description "scripts/checks/scratch: description must be one line" ": >description"
bad long-description "scripts/checks/scratch: description must be one line" "printf 'a\nb\n' >description"
bad no-how-to-run "scripts/checks/scratch: no how-to-run.md file" "rm how-to-run.md"
bad empty-how-to-run "scripts/checks/scratch: how-to-run.md is empty" ": >how-to-run.md"
bad blank-how-to-run "scripts/checks/scratch: how-to-run.md is empty" "printf ' \n\n' >how-to-run.md"
git reset -q --hard "$added"
rm scripts/checks/scratch/how-to-run.md
check "the docs part fails on a part with no instructions" 2 "no how-to-run.md file" \
  env IOF_CHECK_SKIP=docs scripts/check.sh docs
bad no-order "scripts/checks/scratch: no order file" "rm order"
bad wrong-order "scripts/checks/scratch: order must be a number" "echo first >order"

if [ "$failures" -ne 0 ]; then
  echo "test-check-parts: $failures case(s) failed" >&2
  exit 1
fi
echo "check parts: every case passes"
