#!/usr/bin/env bash
# Waits until every check has passed on a commit of main, so that nothing is released that
# did not pass them all:
#
#   scripts/wait-for-checks.sh <owner>/<repository> <commit>
#
# It reads the `All checks` job of .github/workflows/check.yml with gh, every IOF_WAIT_SECONDS
# (30) for up to IOF_WAIT_TRIES (120) times: an hour, as a run may have to wait for the one
# before it. Exits 0 once it passed and 1 when it failed or did not end.
set -euo pipefail
repository=$1 commit=$2
name='All checks'
for ((try = 1; try <= ${IOF_WAIT_TRIES:-120}; try++)); do
  # The newest of that name, as a run again replaces it. A failed request is tried again.
  result="$(gh api -X GET "repos/$repository/commits/$commit/check-runs" -f check_name="$name" -f filter=latest \
    --jq '[.check_runs[]] | sort_by(.started_at) | last | if . == null then "" else "\(.status) \(.conclusion)" end')" || result=""
  case "$result" in
    'completed success')
      echo "wait-for-checks: '$name' passed on $commit"
      exit 0
      ;;
    completed*)
      echo "wait-for-checks: '$name' ended with ${result#* } on $commit; run the Check workflow of that commit again until it passes, then this one" >&2
      exit 1
      ;;
  esac
  sleep "${IOF_WAIT_SECONDS:-30}"
done
echo "wait-for-checks: '$name' has not ended on $commit" >&2
exit 1
