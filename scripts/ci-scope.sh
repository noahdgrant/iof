#!/usr/bin/env bash
# Says how much of the checks a run of .github/workflows/check.yml runs, as one word:
#
#   quick      only the quick jobs: a draft, or release-please's release change request, which
#              changes versions and the changelog alone
#   documents  all but the device tests: a pull request that changes documents alone
#   full       everything: any other pull request that is ready, and every push to main
#
# It reads EVENT (the event's name), DRAFT (true for a draft), HEAD_REF (the pull request's
# branch) and FORK (true when that branch is a fork's), and the checkout, which for a pull
# request is GitHub's merge of it, with its parents.
#
# Documents are the files in docs/, design/, requirements/ and research/ and the Markdown at
# the root. None of the device tests this leaves out reads them; those of the server, the web
# UI, the guides and Linux do, and run. When it cannot tell, it says full.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ "${EVENT:-}" != pull_request ]; then
  echo full
elif [ "${DRAFT:-}" = true ]; then
  echo quick
elif [ "${FORK:-}" = false ] && [[ "${HEAD_REF:-}" == release-please--branches--* ]]; then
  echo quick
elif changed="$(git diff --name-only --no-renames HEAD^1 HEAD)" && [ -n "$changed" ] &&
  ! grep -qvE '^((docs|design|requirements|research)/|[^/]+\.md$)' <<<"$changed"; then
  echo documents
else
  echo full
fi
