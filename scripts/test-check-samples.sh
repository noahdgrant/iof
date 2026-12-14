#!/usr/bin/env bash
# Tests that a sample joins the checks by its own files (scripts/checks/lib.sh): in a scratch
# copy of the repository, a new sample with a check-paths file and a host-test project is
# built and tested by the core part's run, and selected by scripts/changed-parts.sh, with no
# edit under scripts/checks/. In the copy the agent is a project with nothing in it, and the
# core part's other checks pass at once, so only the sample is built. Needs cmake and a C
# compiler.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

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
git ls-files -z --cached --others --exclude-standard -- scripts |
  while IFS= read -r -d '' file; do [ ! -e "$file" ] || printf '%s\0' "$file"; done |
  tar --null --files-from=- -cf - | tar -xf - -C "$copy"
cd "$copy"
for script in check-core-calls check-core-no-zephyr test-check-core-calls \
  test-check-core-no-zephyr test-check-samples test-download-cmake test-footprint \
  test-footprint-table test-linux-guide test-nuttx; do
  echo '#!/usr/bin/env bash' >"scripts/$script.sh"
done
mkdir agent
printf '%s\n' 'cmake_minimum_required(VERSION 3.16)' 'project(agent NONE)' 'enable_testing()' \
  '# sorted:start' '# sorted:end' >agent/CMakeLists.txt
git init -q
commit() { git add -A && git -c user.name=t -c user.email=t@t commit -q -m "$1"; }
commit base
base="$(git rev-parse HEAD)"

# A new sample, and nothing else. Its project has a test of its own, and one that is not,
# as the agent's are when a sample adds the agent's directory without building its tests.
sample=samples/scratch/app
mkdir -p "$sample/test" "$sample/src"
printf '# What reads this sample.\ncore .\ndocs ^src/main\\.c$\n' >"$sample/check-paths"
cat >"$sample/test/CMakeLists.txt" <<'CMAKE'
cmake_minimum_required(VERSION 3.16)
project(scratch C)
enable_testing()
if(NOT FETCHCONTENT_SOURCE_DIR_ZCBOR MATCHES "/agent/_deps/zcbor-src$")
  message(FATAL_ERROR "no zcbor from the agent's build")
endif()
add_executable(scratch_test ../src/main.c)
add_test(NAME sample_scratch_app COMMAND scratch_test)
add_test(NAME agent_not_built COMMAND no-such-program)
CMAKE
echo 'int main(void) { return 0; }' >"$sample/src/main.c"
commit sample
added="$(git rev-parse HEAD)"

check "core builds and runs a new sample's tests" 0 "1/1 Test #1: sample_scratch_app" \
  bash scripts/checks/core/run

echo 'int main(void) { return 1; }' >"$sample/src/main.c"
check "a sample's failing test fails core" 8 "sample_scratch_app" bash scripts/checks/core/run

git reset -q --hard "$added"
sed -i 's/NAME sample_scratch_app/NAME scratch_app/' "$sample/test/CMakeLists.txt"
check "a project with no sample_ test fails core" 8 "No tests were found" bash scripts/checks/core/run

git reset -q --hard "$added"
sed -i '/^core /d' "$sample/check-paths"
echo 'int main(void) { return 1; }' >"$sample/src/main.c"
check "a sample that does not name core is another part's" 0 "" bash scripts/checks/core/run

git reset -q --hard "$added"
rm "$sample/check-paths"
check "a host-test project with no check-paths fails core" 1 \
  "$sample: a host-test project and no check-paths file" bash scripts/checks/core/run

# change <file>: commits a change to it on the commit that added the sample, and prints the
# parts it selects.
change() {
  git reset -q --hard "$added"
  mkdir -p "$(dirname "$1")"
  echo '# changed' >>"$1"
  commit change
  scripts/changed-parts.sh "$added"
}
# selects <case> <want, one part per line> <changed file>
selects() {
  local got
  got="$(change "$3")"
  if [ "$got" != "$2" ]; then
    printf 'FAIL %s: expected\n%s\ngot\n%s\n' "$1" "$2" "$got"
    failures=$((failures + 1))
  fi
}
selects "any file of the sample" core "$sample/src/other.c"
selects "a file one of its patterns names" $'docs\ncore' "$sample/src/main.c"
# A file no pattern matches runs docs, which names it and fails.
selects "its patterns stop at its directory" docs samples/scratch/other/src/main.c
selects "its check-paths" $'docs\ncore' "$sample/check-paths"
git reset -q --hard "$base"
# Removing a sample runs docs and the parts its check-paths named.
got="$(scripts/changed-parts.sh "$added")"
if [ "$got" != $'docs\ncore' ]; then
  printf 'FAIL removing a sample runs docs and its parts: got\n%s\n' "$got"
  failures=$((failures + 1))
fi

# bad <case> <the check-paths line> <text of the refusal>: the last line, with no newline.
bad() {
  git reset -q --hard "$added"
  printf '%s' "$2" >>"$sample/check-paths"
  check "$1" 2 "$3" scripts/changed-parts.sh ""
}
bad unknown-part 'croe .' "$sample/check-paths: no part 'croe'"
bad no-pattern 'zephyr' "$sample/check-paths: 'zephyr' has no pattern"

if [ "$failures" -ne 0 ]; then
  echo "test-check-samples: $failures case(s) failed" >&2
  exit 1
fi
echo "check samples: every case passes"
