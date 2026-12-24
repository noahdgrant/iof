#!/usr/bin/env bash
# The repository's checks, in parts that each run on their own:
#
#   scripts/check.sh [part...]    run the parts named, or every part when none is named
#   scripts/check.sh --list       print every part and its description, one per line,
#                                 separated by a tab, in the order they run
#   scripts/check.sh --quick      run the parts of the quick jobs, which a draft pull request
#                                 runs on each push (what ns runs)
#   scripts/check.sh --job <job>  run the parts of the CI job <job> (scripts/checks/<part>/job)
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
# runs several units at once can set it to skip its slowest parts, since CI runs them all
# before a merge. CI never skips one: with CI set, the variable is an error.
# Exits 0 when every part named passes, 2 on an unknown or badly declared part, 3 when a
# check is already running, and otherwise as the first check that fails.
set -euo pipefail
# The jobs that every pull request runs on each push, a draft too, in five minutes. They are
# the ones .github/workflows/check.yml starts without waiting for its scope job.
quick_jobs=(docs agent-core server server-tests web)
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
# parts_of <job>...: the parts of these jobs, in the order they run.
parts_of() {
  local part
  for part in "${parts[@]}"; do
    [[ " $* " != *" $(cat "scripts/checks/$part/job") "* ]] || echo "$part"
  done
}
if [ "${1:-}" = --quick ] && [ $# -eq 1 ]; then
  mapfile -t chosen < <(parts_of "${quick_jobs[@]}")
  set -- "${chosen[@]}"
elif [ "${1:-}" = --job ] && [ $# -eq 2 ]; then
  mapfile -t chosen < <(parts_of "$2")
  # Not every part, as no part named would run.
  if [ ${#chosen[@]} -eq 0 ]; then
    echo "scripts/check.sh: no part names the job '$2' in its job file (scripts/checks/lib.sh)" >&2
    exit 2
  fi
  set -- "${chosen[@]}"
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

run_checks() {
  local part status
  if [ $# -eq 0 ]; then set -- "${parts[@]}"; fi
  for part in "$@"; do
    if [[ " ${skip[*]} " == *" $part "* ]]; then
      echo "check: $part: left to CI (IOF_CHECK_SKIP)"
      continue
    fi
    echo "check: $part: started"
    status=0
    bash "scripts/checks/$part/run" || status=$?
    if [ "$status" != 0 ]; then
      echo "check: $part: failed (exit $status)"
      exit "$status"
    fi
    echo "check: $part: passed"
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
