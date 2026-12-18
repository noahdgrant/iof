#!/usr/bin/env bash
# Posts the report sync.sh wrote as a note on a GitLab merge request, or changes the note it
# posted before, so a merge request holds one. It needs curl and jq.
#
#   post-gitlab.sh <report> <merge request iid>
#
# It reads IOF_NOTE_TOKEN, a token with the api scope, and GitLab CI's CI_API_V4_URL and
# CI_PROJECT_ID, the API and the project the merge request is in.
set -euo pipefail

report=$1
iid=$2
api=${CI_API_V4_URL:?set CI_API_V4_URL to the GitLab REST API}
project=${CI_PROJECT_ID:?set CI_PROJECT_ID to the project of the merge request}
token=${IOF_NOTE_TOKEN:?set IOF_NOTE_TOKEN to a token with the api scope}
marker='<!-- iof flag sync -->'
notes="$api/projects/$project/merge_requests/$iid/notes"

call() {
  curl --fail-with-body --silent --show-error --retry 3 \
    -H "PRIVATE-TOKEN: $token" -H "Content-Type: application/json" "$@"
}

body=$(jq -Rs '{body: .}' "$report")
# The note this posted before, if any: the first of the merge request's notes that starts
# with the marker. A merge request with more than 100 notes gets a new one.
earlier=$(call "$notes?per_page=100&sort=asc" |
  jq -r --arg marker "$marker" 'map(select(.body | startswith($marker))) | first | .id // empty')
if [ -n "$earlier" ]; then
  call -X PUT "$notes/$earlier" -d "$body" >/dev/null
else
  call -X POST "$notes" -d "$body" >/dev/null
fi
