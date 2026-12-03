#!/usr/bin/env bash
# Prints release notes with the agent's flash and RAM section from scripts/footprint.sh
# at the end (IOF-100). The release workflow runs it on the release's notes. A section an
# earlier run added is replaced, not repeated, and every other part of the notes is kept.
#
# Usage: scripts/release-notes-footprint.sh <notes file> <section file>
set -euo pipefail
if [ $# -ne 2 ]; then
  echo "usage: scripts/release-notes-footprint.sh <notes file> <section file>" >&2
  exit 2
fi
# Reads both files before printing, so a missing one prints nothing.
body="$(cat "$1")"
section="$(cat "$2")"
# Drops the earlier section, up to the next heading, then the blank lines at the end.
kept="$(awk '/^## / { line = $0; sub(/\r$/, "", line); skip = (line == "## Agent flash and RAM") } !skip' <<<"$body" |
  awk '/^\r?$/ { blank = blank $0 "\n"; next } { printf "%s%s\n", blank, $0; blank = "" }')"
if [ -n "$kept" ]; then
  printf '%s\n\n' "$kept"
fi
printf '%s\n' "$section"
