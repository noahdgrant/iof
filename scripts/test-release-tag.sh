#!/usr/bin/env bash
# Tests scripts/release-tag.sh, which picks the tag the release workflow releases and
# whether it publishes the release, for each way the workflow starts.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

# expect "<case>" "<exit>" "<output>" NAME=value...
expect() {
  local case="$1" want_exit="$2" want="$3" got exit=0
  shift 3
  got="$(env -i PATH="$PATH" "$@" scripts/release-tag.sh 2>"$work/err")" || exit=$?
  if [ "$exit" != "$want_exit" ] || [ "$got" != "$want" ]; then
    printf 'release-tag: %s: expected exit %s and\n%s\ngot exit %s and\n%s\n%s\n' \
      "$case" "$want_exit" "$want" "$exit" "$got" "$(cat "$work/err")" >&2
    status=1
  fi
}

expect "a tag pushed by hand is released and its release left as it is" 0 $'tag=v0.2.0\npublish=false' \
  EVENT=push REF_TYPE=tag REF_NAME=v0.2.0
expect "a pre-release tag pushed by hand is released as before" 0 $'tag=v1.0.0-rc.1\npublish=false' \
  EVENT=push REF_TYPE=tag REF_NAME=v1.0.0-rc.1
expect "a push to main that made a release releases its tag and publishes it" 0 $'tag=v0.2.0\npublish=true' \
  EVENT=push REF_TYPE=branch REF_NAME=main CREATED=true CREATED_TAG=v0.2.0
expect "a push to main that made no release releases nothing" 0 $'tag=\npublish=false' \
  EVENT=push REF_TYPE=branch REF_NAME=main CREATED= CREATED_TAG=
expect "a release made with no tag is an error" 1 "" \
  EVENT=push REF_TYPE=branch REF_NAME=main CREATED=true CREATED_TAG=
expect "a run by hand releases the tag it names and publishes it" 0 $'tag=v0.2.0\npublish=true' \
  EVENT=workflow_dispatch REF_TYPE=branch REF_NAME=main INPUT_TAG=v0.2.0 INPUT_PUBLISH=true
expect "a run by hand can leave the release a draft" 0 $'tag=v0.2.0\npublish=false' \
  EVENT=workflow_dispatch REF_TYPE=branch REF_NAME=main INPUT_TAG=v0.2.0 INPUT_PUBLISH=false
expect "a run by hand with no tag is an error" 2 "" \
  EVENT=workflow_dispatch REF_TYPE=branch REF_NAME=main INPUT_TAG= INPUT_PUBLISH=true
expect "a run by hand with a tag that is not a release tag is an error" 2 "" \
  EVENT=workflow_dispatch REF_TYPE=branch REF_NAME=main 'INPUT_TAG=main;rm' INPUT_PUBLISH=true
expect "another event is an error" 2 "" \
  EVENT=pull_request REF_TYPE=branch REF_NAME=main

[ "$status" = 0 ] && echo "release tag: each trigger releases the right tag and publishes only a release-please or requested release"
exit "$status"
