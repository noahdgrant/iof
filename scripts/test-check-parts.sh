#!/usr/bin/env bash
# Tests that a part of the checks declares itself (scripts/checks/lib.sh): in a scratch copy
# of the repository, adding only a part's directory is enough for scripts/check.sh --list,
# scripts/check.sh <part>, scripts/check.sh --changed and scripts/changed-parts.sh to pick
# it up, and a directory that declares a part badly is refused.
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
# Its patterns read the server too, and the last line has no newline.
declare_part() {
  mkdir "scripts/checks/$1"
  echo "echo the $1 part ran" >"scripts/checks/$1/run"
  printf '# What it reads.\n^%s/\n^server/' "$1" >"scripts/checks/$1/paths"
  echo "A part added by a test" >"scripts/checks/$1/description"
  echo "$2" >"scripts/checks/$1/order"
}
declare_part scratch 150
commit scratch
added="$(git rev-parse HEAD)"

check "--list prints the part in its place" 0 $'\nscratch\tA part added by a test\nprotocol\t' scripts/check.sh --list
check "the part runs by name" 0 "the scratch part ran" scripts/check.sh scratch
check "the part can be left to CI" 0 "scratch: left to CI" env IOF_CHECK_SKIP=scratch scripts/check.sh scratch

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
bad no-order "scripts/checks/scratch: no order file" "rm order"
bad wrong-order "scripts/checks/scratch: order must be a number" "echo first >order"

if [ "$failures" -ne 0 ]; then
  echo "test-check-parts: $failures case(s) failed" >&2
  exit 1
fi
echo "check parts: every case passes"
