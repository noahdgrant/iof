#!/usr/bin/env bash
# The repository's checks, in parts that each run on their own:
#
#   scripts/check.sh [part...]    run the parts named, or every part when none is named
#   scripts/check.sh --list       print every part and its description, one per line,
#                                 separated by a tab, in the order they run
#   scripts/check.sh --changed    run the parts the work in progress affects: those
#                                 scripts/changed-parts.sh prints for the working tree
#                                 against the merge base with origin/main, or every part
#                                 when that does not resolve (what ns runs)
#
# Each part declares itself in a directory under scripts/checks/ (scripts/checks/lib.sh says
# how), so a part is added there and nowhere here.
# IOF_CHECK_SKIP, a space-separated list of parts, leaves those parts to CI: a machine that
# runs several units at once can set it to skip its slowest parts, since each change
# request's checks run them all. CI never skips one: with CI set, the variable is an error.
# Exits 0 when every part named passes, 2 on an unknown or badly declared part, and
# otherwise as the first check that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo and cddl install to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
declared="$(parts_in scripts/checks)"
parts=()
for part in $declared; do
  [ ! -f "scripts/checks/$part/run" ] || parts+=("$part")
done
if [ "${1:-}" = --list ] && [ $# -eq 1 ]; then
  for part in "${parts[@]}"; do
    printf '%s\t%s\n' "$part" "$(cat "scripts/checks/$part/description")"
  done
  exit 0
fi
if [ "${1:-}" = --changed ] && [ $# -eq 1 ]; then
  # A part with no run script is another workflow's. No parts left, as when only a fuzz
  # target changed, runs every part.
  base="$(git merge-base origin/main HEAD 2>/dev/null || true)"
  changed="$(scripts/changed-parts.sh --worktree "$base")"
  set --
  for part in $changed; do
    [ ! -f "scripts/checks/$part/run" ] || set -- "$@" "$part"
  done
fi
skip=(${IOF_CHECK_SKIP:-})
if [ ${#skip[@]} -gt 0 ] && [ -n "${CI:-}" ]; then
  echo "scripts/check.sh: IOF_CHECK_SKIP is set in CI, which must run every part" >&2
  exit 2
fi
for part in "$@" "${skip[@]}"; do
  known=false
  for each in "${parts[@]}"; do [ "$part" != "$each" ] || known=true; done
  if ! "$known"; then
    echo "scripts/check.sh: no part '$part'; scripts/check.sh --list prints the parts" >&2
    exit 2
  fi
done
# Every check is a part of this script, so .nightshift/check must run only this script.
if [ "$(cat .nightshift/check)" != "scripts/check.sh --changed" ]; then
  echo ".nightshift/check: must hold only scripts/check.sh --changed; add checks as parts under scripts/checks/" >&2
  exit 1
fi
# Which parts CI runs for a change request (scripts/changed-parts.sh).
scripts/test-changed-parts.sh
# On every run, as an apt command can come in with any part's files.
scripts/check-ci-installs.py

if [ $# -eq 0 ]; then set -- "${parts[@]}"; fi
for part in "$@"; do
  if [[ " ${skip[*]} " == *" $part "* ]]; then
    echo "$part: left to CI (IOF_CHECK_SKIP)"
    continue
  fi
  bash "scripts/checks/$part/run"
done
