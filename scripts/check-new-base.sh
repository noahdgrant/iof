#!/usr/bin/env bash
# Fails when the base branch of a pull request changed after its checks last started: check.yml
# chose their parts by what the pull request changed from the old base, and All checks keeps
# that result. Closing and reopening the pull request, or a push to it, starts them again. Running
# the old run again does not, as that checks out the merge into the old base.
#
#   scripts/check-new-base.sh <pull request's number>
#
# Reads ACTION, the event's action, and NEW_BASE, not empty when the event changes the base,
# HEAD, the pull request's head commit, and REPO, owner/name. Needs gh, whose token may read
# pull requests and actions.
set -euo pipefail
number="${1:?usage: scripts/check-new-base.sh <pull request>}"

stale() {
  echo "::error::The base branch changed after the checks started, so their result is for the old one. Close and reopen the pull request, or push to it, to run them again."
  exit 1
}

# check.yml runs on every other event, against the base of the moment.
[ "$ACTION" = edited ] || exit 0
[ -z "$NEW_BASE" ] || stale

# An edit of the title or the body: the base may have changed before it. Times are ISO 8601 in
# UTC, which sort as text.
# shellcheck disable=SC2016
changed="$(scripts/retry.sh gh api graphql -F number="$number" -f owner="${REPO%/*}" -f name="${REPO#*/}" -f query='
  query($owner: String!, $name: String!, $number: Int!) {
    repository(owner: $owner, name: $name) {
      pullRequest(number: $number) {
        timelineItems(last: 1, itemTypes: [BASE_REF_CHANGED_EVENT, AUTOMATIC_BASE_CHANGE_SUCCEEDED_EVENT]) {
          nodes {
            ... on BaseRefChangedEvent { createdAt }
            ... on AutomaticBaseChangeSucceededEvent { createdAt }
          }
        }
      }
    }
  }' --jq '.data.repository.pullRequest.timelineItems.nodes[].createdAt')"
[ -n "$changed" ] || exit 0
started="$(scripts/retry.sh gh api \
  "repos/$REPO/actions/workflows/check.yml/runs?event=pull_request&head_sha=$HEAD&per_page=100" \
  --jq '[.workflow_runs[].created_at] | max // empty')"
[[ "$started" > "$changed" ]] || stale
