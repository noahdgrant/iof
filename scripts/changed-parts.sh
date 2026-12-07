#!/usr/bin/env bash
# Prints the parts of the checks a change request runs, one per line, in their order: each
# part declared under scripts/checks/ with a pattern in its paths file that matches a file
# changed between the base commit and HEAD. A file an `all` pattern of
# scripts/checks/shared-paths.txt matches, or one no pattern matches, runs every part, and
# so does an empty or missing base commit, as on a push.
# It fetches the base commit from origin when the clone lacks it, as a shallow one does.
# The parts are scripts/check.sh's and those of other workflows; CI runs only those it prints. With
# --worktree it compares the base commit with the working tree instead of HEAD, untracked
# files included, so a change not yet committed counts too: .nightshift/check runs the
# parts it prints for the work in progress.
#
#   scripts/changed-parts.sh [--worktree] [base commit]
#
# Exits 0 when it prints the parts, 2 when it cannot read the changes or a part is badly
# declared.
set -euo pipefail
checks="$(dirname "$0")/checks"
# shellcheck source=scripts/checks/lib.sh
. "$checks/lib.sh"
worktree=false
if [ "${1:-}" = --worktree ]; then
  worktree=true
  shift
fi
base="${1:-}"

declared="$(parts_in "$checks")"
parts=() patterns=() owners=()
for part in $declared; do
  parts+=("$part")
  while read -r pattern || [ -n "$pattern" ]; do
    [ -z "$pattern" ] || [[ "$pattern" == '#'* ]] && continue
    owners+=("$part") patterns+=("$pattern")
  done <"$checks/$part/paths"
done
# The patterns of no part: `all` runs every part, `none` runs none.
while read -r owner pattern || [ -n "$owner" ]; do
  [ -z "$owner" ] || [[ "$owner" == '#'* ]] && continue
  owners+=("$owner") patterns+=("$pattern")
done <"$checks/shared-paths.txt"

every() { printf '%s\n' "${parts[@]}"; exit 0; }
[ -n "$base" ] || every

if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
  git fetch -q --depth=1 origin "$base" || { echo "changed-parts: cannot fetch the base commit $base from origin" >&2; exit 2; }
fi
if "$worktree"; then
  changed="$(git diff --name-only --no-renames "$base" && git ls-files --others --exclude-standard)" || exit 2
else
  changed="$(git diff --name-only --no-renames "$base" HEAD)" || exit 2
fi

declare -A run=()
while IFS= read -r file; do
  [ -n "$file" ] || continue
  listed=false
  for i in "${!patterns[@]}"; do
    if [[ "$file" =~ ${patterns[$i]} ]]; then
      [ "${owners[$i]}" != all ] || every
      listed=true
      [ "${owners[$i]}" = none ] || run[${owners[$i]}]=1
    fi
  done
  "$listed" || every
done <<<"$changed"

for part in "${parts[@]}"; do
  if [ -n "${run[$part]:-}" ]; then echo "$part"; fi
done
