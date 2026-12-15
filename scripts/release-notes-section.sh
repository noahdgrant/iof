#!/usr/bin/env bash
# Prints release notes with a section at the end: the agent's costs from
# scripts/footprint-table.py (IOF-288), the server's load from scripts/load-table.py (IOF-250)
# or the flag set sizes (IOF-255). The release workflow
# runs it on the release's notes. The section file starts with its `## ` heading. A
# section of that heading that an earlier run added is replaced, not repeated, and every
# other part of the notes is kept.
#
# Usage: scripts/release-notes-section.sh <notes file> <section file>
set -euo pipefail
if [ $# -ne 2 ]; then
  echo "usage: scripts/release-notes-section.sh <notes file> <section file>" >&2
  exit 2
fi
# Reads both files before printing, so a missing one prints nothing.
body="$(cat "$1")"
section="$(cat "$2")"
heading="${section%%$'\n'*}"
heading="${heading%$'\r'}"
if [[ $heading != '## '* ]]; then
  echo "release-notes-section: $2 does not start with a '## ' heading" >&2
  exit 1
fi
# Drops the earlier section, up to the next heading, then the blank lines at the end.
kept="$(awk -v heading="$heading" '/^## / { line = $0; sub(/\r$/, "", line); skip = (line == heading) } !skip' <<<"$body" |
  awk '/^\r?$/ { blank = blank $0 "\n"; next } { printf "%s%s\n", blank, $0; blank = "" }')"
if [ -n "$kept" ]; then
  printf '%s\n\n' "$kept"
fi
printf '%s\n' "$section"
