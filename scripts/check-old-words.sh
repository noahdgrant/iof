#!/usr/bin/env bash
# Checks that disabling a flag is not called by the name it had
# (requirements/iof/decisions/2026-12-14-disable-and-enable.md): the names the API, the tools
# and the agent used, and the ways a sentence said it. Killing a process is not among them.
# scripts/check.sh runs it whatever the parts, as any part's files can bring the word back.
#
#   scripts/check-old-words.sh [repository]
#
# It leaves out the records of their day, which are the decisions, the changelog and the
# research, and the migrations and the test that start from a database of before. Exits 1
# naming each line it finds.
set -euo pipefail
cd "${1:-$(git rev-parse --show-toplevel)}"
words=(
  'flags?[._]kill' 'kill_(flag|lifted)' 'lift_?kill' 'FlagsKill' 'REASON_KILL' 'Reason::Kill'
  'restore_on_lift' '\bkilled"? ?[:=]' 'flags/[^ ]+/kill\b' '\bflag (kill|lift)\b'
  '\bkill(s|ed|ing)? (a|an|any|each|every|the|this) ([a-z]+ )?flag'
  '\bflags? (\w+ )?(is|are|was|were) (not )?killed' '\bkills included' '\ba kill( [^s-]|[^ a-z-])'
  '\blift(s|ed|ing)? (a|any|its|no|the) kill'
)
found=0
# 1 is no line found, and above it is a search that failed.
git grep --untracked -nIiE "$(IFS='|'; echo "${words[*]}")" -- . \
  ':!CHANGELOG.md' ':!research' ':!*/decisions/*' ':!server/iof-server/migrations*' \
  ':!server/iof-server/tests/disabled_flags.rs' ':!scripts/*check-old-words.sh' || found=$?
case $found in
  0) echo 'check-old-words: these call disabling a flag by its old name; say disable and enable' >&2; exit 1 ;;
  1) echo 'check-old-words: no file calls disabling a flag by its old name' ;;
  *) exit "$found" ;;
esac
