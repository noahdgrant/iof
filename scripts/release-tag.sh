#!/usr/bin/env bash
# Prints the tag the release workflow releases and whether it publishes the release, as
# lines for $GITHUB_OUTPUT: tag=<tag or empty> and publish=true|false.
#
# - A v* tag pushed by hand releases that tag. Its release, made by hand or by the
#   workflow, is left a draft or public as it is.
# - A push to main releases the tag release-please has just made (CREATED=true,
#   CREATED_TAG), and publishes its draft; a push that made no release releases nothing.
# - A run by hand (workflow_dispatch) releases INPUT_TAG, a tag that already exists, and
#   publishes it when INPUT_PUBLISH is true. It releases again a tag whose run failed.
#
# Reads EVENT, REF_TYPE, REF_NAME, CREATED, CREATED_TAG, INPUT_TAG and INPUT_PUBLISH
# from the environment. Exits 2 on an event it does not run on or a run by hand that
# names no release tag, 1 when release-please says it made a release but names no tag.
set -euo pipefail
tag=
publish=false
case "${EVENT:-}/${REF_TYPE:-}" in
  push/tag)
    tag="${REF_NAME:-}"
    ;;
  push/branch)
    if [ "${CREATED:-}" = true ]; then
      tag="${CREATED_TAG:-}"
      publish=true
      [ -n "$tag" ] || { echo "release-tag: release-please made a release but named no tag" >&2; exit 1; }
    fi
    ;;
  workflow_dispatch/*)
    tag="${INPUT_TAG:-}"
    if ! [[ "$tag" =~ ^v[0-9][0-9A-Za-z.+-]*$ ]]; then
      echo "release-tag: name a release tag, such as v0.2.0, not '$tag'" >&2
      exit 2
    fi
    [ "${INPUT_PUBLISH:-}" = true ] && publish=true
    ;;
  *)
    echo "release-tag: the release workflow does not run on ${EVENT:-no event}" >&2
    exit 2
    ;;
esac
printf 'tag=%s\npublish=%s\n' "$tag" "$publish"
