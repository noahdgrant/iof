#!/usr/bin/env bash
# Posts the report sync.sh wrote as a comment on a GitHub pull request, or changes the
# comment it posted before, so a change request holds one. It needs curl and jq.
#
#   post-github.sh <report> <pull request number>
#
# It reads IOF_GITHUB_TOKEN, a token that may write pull requests, IOF_GITHUB_REPOSITORY,
# owner/name, and IOF_GITHUB_API, GitHub's REST API, which the Action sets from its inputs.
set -euo pipefail

report=$1
number=$2
api=${IOF_GITHUB_API:-https://api.github.com}
repository=${IOF_GITHUB_REPOSITORY:?set IOF_GITHUB_REPOSITORY to owner/name}
token=${IOF_GITHUB_TOKEN:?set IOF_GITHUB_TOKEN to a token that may write pull requests}
marker='<!-- iof flag sync -->'

call() {
  curl --fail-with-body --silent --show-error --retry 3 \
    -H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" "$@"
}

body=$(jq -Rs '{body: .}' "$report")
# The comment this posted before, if any: the first of the pull request's comments that
# starts with the marker. A pull request with more than 100 comments gets a new one.
earlier=$(call "$api/repos/$repository/issues/$number/comments?per_page=100" |
  jq -r --arg marker "$marker" 'map(select(.body | startswith($marker))) | first | .id // empty')
if [ -n "$earlier" ]; then
  call -X PATCH "$api/repos/$repository/issues/comments/$earlier" -d "$body" >/dev/null
else
  call -X POST "$api/repos/$repository/issues/$number/comments" -d "$body" >/dev/null
fi
