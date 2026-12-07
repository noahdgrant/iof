#!/usr/bin/env bash
# Tests IOF_CHECK_SKIP in scripts/check.sh: a part it names is left to CI and not run, an
# unknown part in it is refused, and CI refuses it outright.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0

# check <case> <want exit code> <text the output must contain> <command...>
check() {
  local name=$1 want=$2 text=$3 out code=0
  shift 3
  out=$("$@" 2>&1) || code=$?
  if [ "$code" != "$want" ] || [[ "$out" != *"$text"* ]]; then
    echo "FAIL $name: exit $code (want $want), output:"
    echo "$out" | tail -5
    failures=$((failures + 1))
  else
    echo "PASS $name"
  fi
}

check "a skipped part is left to CI" 0 "docs: left to CI (IOF_CHECK_SKIP)" \
  env -u CI IOF_CHECK_SKIP=docs scripts/check.sh docs
check "an unknown part is refused" 2 "no part 'nope'" \
  env -u CI IOF_CHECK_SKIP=nope scripts/check.sh docs
check "CI refuses the variable" 2 "IOF_CHECK_SKIP is set in CI" \
  env CI=true IOF_CHECK_SKIP=docs scripts/check.sh docs

[ "$failures" = 0 ] || exit 1
echo "check skip: all cases pass"
