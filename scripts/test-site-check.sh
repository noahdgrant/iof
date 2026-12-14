#!/usr/bin/env bash
# Tests the site part (scripts/checks/site/run) with a stand-in for the build: a machine
# that cannot get the tools (exit 3) skips the website, CI fails, and any other failure of
# the build fails both.
set -euo pipefail
# What a case here leaves out, the part does not (pass_not_kept in scripts/checks/lib.sh).
unset IOF_CHECK_NOT_KEPT
cd "$(git rev-parse --show-toplevel)"
part="$PWD/scripts/checks/site/run"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/scripts"
for name in test-site-check test-fetch-pinned test-build-site; do
  printf '#!/bin/sh\n' >"$work/scripts/$name.sh"
done
printf '#!/bin/sh\nexit "$BUILD_EXIT"\n' >"$work/scripts/build-site.sh"
chmod +x "$work"/scripts/*.sh
failures=0

# case_ <name> <CI> <exit of the build> <exit wanted> <whether it says the site is unchecked>
case_() {
  local out code=0 said=no
  out="$(cd "$work" && CI="$2" BUILD_EXIT="$3" "$part" 2>&1)" || code=$?
  [[ "$out" != *"Website not checked"* ]] || said=yes
  if [ "$code $said" != "$4 $5" ]; then
    echo "FAIL $1: exit $code, skip said: $said (want $4, $5)" >&2
    failures=$((failures + 1))
  fi
}
case_ built-on-a-machine "" 0 0 no
case_ no-tools-on-a-machine "" 3 0 yes
case_ no-tools-in-ci true 3 3 no
case_ broken-on-a-machine "" 1 1 no
case_ broken-in-ci true 1 1 no

if [ "$failures" -ne 0 ]; then
  echo "test-site-check: $failures failure(s)" >&2
  exit 1
fi
echo "site-check: every case passes"
