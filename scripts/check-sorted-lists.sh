#!/usr/bin/env bash
# Checks the lists that every unit adds to: in each file given, the lines between a line
# holding sorted:start and one holding sorted:end are in byte order, one entry a line, so
# two units' entries land apart and merge. A Markdown link sorts by its text, where a
# reader looks for it. Blank lines are not entries, nor is a table's header. Each file given must mark a list. scripts/test-check-sorted-lists.sh tests it.
#
#   scripts/check-sorted-lists.sh <file>...
#
# Exits 0 when every list is sorted, and 1 otherwise, naming the first line out of place.
set -euo pipefail
status=0
for file in "$@"; do
  LC_ALL=C awk -v file="$file" '
    function fail(message) { print message > "/dev/stderr"; failed = 1; exit 1 }
    # The line as it renders: each [text](target) reduced to its text.
    function rendered(line,    link) {
      while (match(line, /\[[^][]*\]\([^()]*\)/)) {
        link = substr(line, RSTART, RLENGTH)
        line = substr(line, 1, RSTART - 1) substr(link, 2, index(link, "](") - 2) substr(line, RSTART + RLENGTH)
      }
      return line
    }
    function entry(key) {
      if (last != "" && key < last) fail(file ":" NR ": \047" $0 "\047 sorts before the entry above it")
      last = key
    }
    /sorted:start/ { listing = 1; lists++; last = ""; next }
    /sorted:end/ { listing = 0; next }
    !listing || /^[ \t]*$/ { next }
    /^\|[-| :]+\|$/ { last = ""; next }
    /^\|/ && !table[lists]++ { next }
    # Appending "" compares the two as strings, never as numbers.
    { entry(rendered($0) "") }
    END {
      if (failed) exit 1
      if (!lists) fail(file ": no list marked sorted:start")
      if (listing) fail(file ": a list has no sorted:end")
    }
  ' "$file" || status=1
done
exit "$status"
