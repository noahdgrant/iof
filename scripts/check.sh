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
#   scripts/check.sh --job <job> [part...]
#                                 run those of the parts named that the CI job <job> runs
#                                 (scripts/checks/<part>/job), and none when it runs none
#                                 of them: what that job runs with the changed parts
#   scripts/check.sh --fresh ...  any of the above, but run each part even when nothing it
#                                 reads has changed since it passed
#
# On a developer's machine a part that passed is not run again while nothing that decides its
# result has changed: the run says `unchanged since it passed`. What decides it is what
# scripts/part-fingerprint.sh prints, taken before the part runs and again after it. A pass is
# recorded, and counts for a week, in iof/check-passes in the user's cache directory
# (XDG_CACHE_HOME, or ~/.cache), so every checkout on the machine shares it. A part that left
# work out (pass_not_kept in scripts/checks/lib.sh), or whose files changed while it ran, is
# not recorded. With CI set, no pass is read or recorded there: a pull request's runs keep
# theirs with scripts/ci-passes.py, and leave out a part that passed before its job starts.
#
# A run writes all it prints to .check.log at the repository's root too, and says so first. A
# line starting `check: ` says when each part starts and how it ends, and the last one how
# the run ended, so a run in the background is followed from the log. Only one runs in a
# workspace at a time: a second exits 3 and leaves the first one's log alone. The lock is
# .check.lock, which the run's processes inherit, so a run that was killed counts as running
# while a part of it still is. A check.sh that a part runs is part of the run it is in.
#
# Each part declares itself in a directory under scripts/checks/ (scripts/checks/lib.sh says
# how), so a part is added there and nowhere here.
# IOF_CHECK_SKIP, a space-separated list of parts, leaves those parts to CI: a machine that
# runs several units at once can set it to skip its slowest parts, since each change
# request's checks run them all. CI never skips one: with CI set, the variable is an error.
# Exits 0 when every part named passes, 2 on an unknown or badly declared part, 3 when a
# check is already running, and otherwise as the first check that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# cargo and cddl install to Cargo's bin directory, which a non-login shell may not have on PATH.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# cargo, pip and rustup try a download again as scripts/network-retries.env says, unless the
# environment says otherwise.
while IFS='=' read -r name value; do
  [[ $name =~ ^[A-Z_]+$ ]] || continue
  [ -n "${!name:-}" ] || export "$name=$value"
done <scripts/network-retries.env
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
fresh=false arguments=()
for argument; do
  if [ "$argument" = --fresh ]; then fresh=true; else arguments+=("$argument"); fi
done
set -- "${arguments[@]}"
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
if [ "${1:-}" = --job ] && [ $# -ge 2 ]; then
  job=$2
  shift 2
  if ! grep -qxF -- "$job" scripts/checks/*/job; then
    echo "scripts/check.sh: no part names the job '$job' in its job file (scripts/checks/lib.sh)" >&2
    exit 2
  fi
  named=("$@")
  set --
  for part in "${named[@]}"; do
    if ! grep -qxF -- "$part" <<<"$declared"; then
      echo "scripts/check.sh: no part '$part'; scripts/check.sh --list prints the parts" >&2
      exit 2
    fi
    [ "$(cat "scripts/checks/$part/job" 2>/dev/null)" != "$job" ] || set -- "$@" "$part"
  done
  # Not every part, as no part named would run.
  if [ $# -eq 0 ]; then
    echo "check: no part of the $job job to run"
    exit 0
  fi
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

# Where passes are recorded, one empty file each, and for how many days one counts. The limit
# bounds the folder, and how long a pass can hide a change that no fingerprint shows.
passes="${XDG_CACHE_HOME:-${HOME:-}/.cache}/iof/check-passes"
pass_days=7

# fingerprint <part>: a hash of what decides the part's result; nothing, so that the part runs
# and is not recorded, in CI and when it cannot tell.
fingerprint() {
  local decides
  [ -z "${CI:-}" ] || return 0
  decides="$(scripts/part-fingerprint.sh "$1" 2>/dev/null)" || return 0
  sha256sum <<<"$decides" | cut -d' ' -f1
}

# passed <part> <fingerprint>: whether the part passed with it, and recently enough to count.
passed() {
  [ -n "$2" ] && [ -n "$(find "$passes/$1-$2" -mmin "-$((pass_days * 1440))" 2>/dev/null)" ]
}

# record <part> <fingerprint>: records the pass, and removes those too old to count. Creating
# an empty file is atomic, and so is removing one, so runs in other checkouts do no harm.
record() {
  { mkdir -p "$passes" && touch "$passes/$1-$2" &&
    find "$passes" -type f -mmin "+$((pass_days * 1440))" -delete; } 2>/dev/null ||
    echo "check: $1: its pass could not be recorded in $passes"
}

run_checks() {
  # Every check is a part of this script, so .nightshift/check must run only this script.
  if [ "$(cat .nightshift/check)" != "scripts/check.sh --changed" ]; then
    echo ".nightshift/check: must hold only scripts/check.sh --changed; add checks as parts under scripts/checks/" >&2
    exit 1
  fi
  # Which parts CI runs for a change request (scripts/changed-parts.sh).
  scripts/test-changed-parts.sh
  # On every run, as an apt command can come in with any part's files.
  scripts/check-ci-installs.py
  # As an old name of disabling a flag can.
  scripts/check-old-words.sh
  # As any part's Rust or build files can share a package's tests or compile in a path.
  scripts/check-package-boundaries.py

  if [ $# -eq 0 ]; then set -- "${parts[@]}"; fi
  for part in "$@"; do
    if [[ " ${skip[*]} " == *" $part "* ]]; then
      echo "check: $part: left to CI (IOF_CHECK_SKIP)"
      continue
    fi
    before="$(fingerprint "$part")"
    if ! "$fresh" && passed "$part" "$before"; then
      echo "check: $part: unchanged since it passed"
      continue
    fi
    echo "check: $part: started"
    # Its record is of a part that passed only once it has (scripts/ci-passes.py).
    [ -z "${GITHUB_RUN_ID:-}" ] || scripts/ci-passes.py keep "$part" started || true
    status=0
    not_kept="$(mktemp)"
    IOF_CHECK_NOT_KEPT="$not_kept" bash "scripts/checks/$part/run" || status=$?
    why="$(cat "$not_kept")"
    rm -f "$not_kept"
    if [ "$status" != 0 ]; then
      echo "check: $part: failed (exit $status)"
      exit "$status"
    fi
    echo "check: $part: passed"
    if [ -z "$before" ]; then
      if [ -n "${GITHUB_RUN_ID:-}" ]; then
        if [ -n "$why" ]; then
          echo "check: $part: no record of its pass is kept: ${why%%$'\n'*}"
        else
          scripts/ci-passes.py keep "$part" passed || echo "check: $part: no record of its pass is kept"
        fi
      fi
      [ -n "${CI:-}" ] || echo "check: $part: runs again next time: scripts/part-fingerprint.sh cannot tell what decides it"
    elif [ -n "$why" ]; then
      echo "check: $part: runs again next time: ${why%%$'\n'*}"
    elif [ "$(fingerprint "$part")" != "$before" ]; then
      echo "check: $part: runs again next time: what it reads changed while it ran"
    else
      record "$part" "$before"
    fi
  done
}

if [ "${IOF_CHECK_RUNNING:-}" = "$PWD" ]; then
  run_checks "$@"
  exit 0
fi
export IOF_CHECK_RUNNING="$PWD"
log="$PWD/.check.log"
exec 9>>.check.lock
# Before the log is opened, which would empty the running check's.
flock -n -E 3 9 || {
  status=$?
  [ "$status" != 3 ] ||
    echo "scripts/check.sh: a check is already running in this workspace; wait for it to finish, following $log" >&2
  exit "$status"
}
# Not `|| status=$?`, which would turn errexit off inside the subshell.
set +e
(
  set -e
  echo "check: log: $log"
  run_checks "$@"
) 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
set -e
if [ "$status" = 0 ]; then result=passed; else result="failed (exit $status)"; fi
echo "check: $result" | tee -a "$log"
# Unlocked by name: a process a part left behind holds the descriptor still.
flock -u 9
exit "$status"
