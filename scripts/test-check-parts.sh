#!/usr/bin/env bash
# Tests that a part of the checks declares itself (scripts/checks/lib.sh): in a scratch copy
# of the repository, adding only a part's directory is enough for scripts/check.sh --list,
# scripts/check.sh <part>, scripts/check.sh --changed and scripts/changed-parts.sh to pick
# it up, and a directory that declares a part badly is refused. With such parts it also tests
# how scripts/check.sh runs them: the log, the progress lines and one run at a time.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
# The copy's checks are run as on a developer's machine, whatever this run's settings are.
unset CI IOF_CHECK_SKIP
# Where its passes are recorded. Cases that run one part again run it --fresh:
# scripts/test-check-unchanged.sh tests when a part runs again.
export XDG_CACHE_HOME="$work/cache"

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
# Its patterns list its job's workflow and read the server too, and the last line has no
# newline.
declare_part() {
  mkdir "scripts/checks/$1"
  echo "echo the $1 part ran" >"scripts/checks/$1/run"
  printf '# What it reads.\n^\\.github/workflows/check-docs\\.yml$\n^%s/\n^server/' "$1" >"scripts/checks/$1/paths"
  echo "A part added by a test" >"scripts/checks/$1/description"
  echo "$2" >"scripts/checks/$1/order"
  echo "Run it: scripts/check.sh $1" >"scripts/checks/$1/how-to-run.md"
  # A CI job that runs whichever of the changed parts names it (scripts/check.sh --job).
  echo docs >"scripts/checks/$1/job"
}
declare_part scratch 150
commit scratch
added="$(git rev-parse HEAD)"

check "--list prints the part in its place" 0 $'\nscratch\tA part added by a test\nprotocol\t' scripts/check.sh --list
check "the part runs by name" 0 "the scratch part ran" scripts/check.sh --fresh scratch
check "the part can be left to CI" 0 "scratch: left to CI" env IOF_CHECK_SKIP=scratch scripts/check.sh scratch

# fail <case>: counts a failure that check does not.
fail() {
  echo "FAIL $1"
  failures=$((failures + 1))
}
log="$(git rev-parse --show-toplevel)/.check.log"
# logged <case> <line the log must hold>
logged() { grep -qxF "$2" "$log" || fail "$1: no line '$2' in the log"; }

# What check.sh runs before any part is stubbed: it is slow, and only its failing is tested.
passing_pre_checks() {
  echo 'exit 0' >scripts/test-changed-parts.sh
  echo '#!/usr/bin/env python3' >scripts/check-ci-installs.py
  echo '#!/usr/bin/env bash' >scripts/check-old-words.sh
  echo '#!/usr/bin/env python3' >scripts/check-package-boundaries.py
}
passing_pre_checks

check "a run says where its log is" 0 "check: log: $log" scripts/check.sh --fresh scratch
logged "the log" "check: scratch: started"
logged "the log" "the scratch part ran"
logged "the log" "check: scratch: passed"
logged "the log" "check: passed"
check "a skipped part has a progress line" 0 "check: scratch: left to CI" env IOF_CHECK_SKIP=scratch scripts/check.sh scratch

echo 'set -e; false; echo not reached' >scripts/checks/scratch/run
check "a failing part ends the run with its exit code" 1 "check: scratch: failed (exit 1)" scripts/check.sh --fresh scratch protocol
logged "a failing part" "check: failed (exit 1)"
! grep -q -e "not reached" -e "check: protocol" "$log" || fail "a failing part: the run went on"
echo 'echo to stderr >&2; exit 7' >scripts/checks/scratch/run
check "a part's own exit code is kept" 7 "check: failed (exit 7)" scripts/check.sh --fresh scratch
logged "stderr" "to stderr"

# failing_pre_check <script> <exit code>: the script has been made to exit with that code.
failing_pre_check() {
  check "a failing $1 ends the run" "$2" "check: failed (exit $2)" scripts/check.sh --fresh scratch
  logged "a failing $1" "check: failed (exit $2)"
  ! grep -q "check: scratch" "$log" || fail "a failing $1: a part still ran"
  passing_pre_checks
}
echo 'exit 5' >scripts/test-changed-parts.sh
failing_pre_check test-changed-parts.sh 5
printf '#!/usr/bin/env python3\nraise SystemExit(6)\n' >scripts/check-ci-installs.py
failing_pre_check check-ci-installs.py 6
printf '#!/usr/bin/env bash\nexit 8\n' >scripts/check-old-words.sh
failing_pre_check check-old-words.sh 8
printf '#!/usr/bin/env python3\nraise SystemExit(9)\n' >scripts/check-package-boundaries.py
failing_pre_check check-package-boundaries.py 9

echo 'scripts/check.sh --list >/dev/null && IOF_CHECK_SKIP=scratch scripts/check.sh scratch' >scripts/checks/scratch/run
check "a part can run check.sh" 0 "check: passed" scripts/check.sh --fresh scratch

# A part that says it is running, then waits to be let go. The timeouts only stop a broken
# test from hanging.
mkfifo "$work/up" "$work/go"
echo "echo >'$work/up'; read -r _ <'$work/go'; echo let go" >scripts/checks/scratch/run
running() { timeout 60 cat "$work/up" >/dev/null; }
let_go() { timeout 60 bash -c 'echo >"$1"' _ "$work/go"; }
refusal="a check is already running in this workspace"

scripts/check.sh --fresh scratch >"$work/first" 2>&1 &
first=$!
running
check "a second run is refused" 3 "$refusal" timeout 60 scripts/check.sh scratch
check "--list still works during a run" 0 scratch scripts/check.sh --list
logged "a refused run leaves the log alone" "check: scratch: started"
let_go
wait "$first" || fail "the first run passes after a second was refused"
logged "the first run's log" "let go"

# Killing check.sh alone leaves its part running, which still counts.
scripts/check.sh --fresh scratch >"$work/killed" 2>&1 &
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
check "a part may leave a process behind" 0 "check: passed" scripts/check.sh --fresh scratch
check "which does not hold the next run up" 0 "check: passed" scripts/check.sh --fresh scratch
kill "$(cat "$work/left")"
git checkout -q scripts

# change <file>: commits a change to it on the commit that added the part.
change() {
  git reset -q --hard "$added"
  mkdir -p "$(dirname "$1")"
  echo changed >>"$1"
  commit change
}
change scratch/file
check "its own files select it" 0 scratch scripts/changed-parts.sh "$added"
if [ "$(scripts/changed-parts.sh "$added")" != scratch ]; then
  echo "FAIL its own files select it alone"
  failures=$((failures + 1))
fi
# .nightshift/check runs scripts/check.sh --changed, against origin/main.
git update-ref refs/remotes/origin/main "$added"
check "--changed runs it" 0 "the scratch part ran" bash .nightshift/check
change server/file
check "a file it shares selects it" 0 $'scratch\nserver\n' scripts/changed-parts.sh "$added"
# Only docs reads a part's instructions, for their links, so editing them runs no other part.
change scratch/file
echo more >>scripts/checks/scratch/how-to-run.md
commit instructions
if [ "$(scripts/changed-parts.sh HEAD~1)" != docs ]; then
  fail "a change to a part's instructions runs docs alone"
fi
git reset -q --hard "$added"

# A part with no run script belongs to another workflow: selected, but not check.sh's.
declare_part elsewhere 160
rm scripts/checks/elsewhere/run
commit elsewhere
check "a part with no run is selected" 0 elsewhere scripts/changed-parts.sh ""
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
  check "$1: changed-parts.sh refuses it" 2 "$2" scripts/changed-parts.sh ""
}
bad no-paths "scripts/checks/scratch: no paths file" "rm paths"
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
