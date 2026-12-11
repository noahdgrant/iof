#!/usr/bin/env bash
# Prints the parts of the checks a change request runs, one per line, in their order: each
# part declared under scripts/checks/ with a pattern in its paths file that matches a file
# changed between the base commit and HEAD, or a pattern for it in a sample's check-paths
# file (scripts/checks/lib.sh, which also says what a Markdown file runs). A changed list of
# patterns runs no pattern's parts: a part's paths file runs that part, a sample's check-paths
# the parts it names before and after the change, and either runs docs, which checks the
# lists. A part's how-to-run.md runs docs alone, which checks its links. A file an `all`
# pattern of scripts/checks/shared-paths.txt matches runs every part, and so does an empty or
# missing base commit, as on a push. A file no pattern matches runs docs alone, which fails
# naming it (--unlisted below), so that a file added or moved without a pattern fails fast.
# It fetches the base commit from origin when the clone lacks it, as a shallow one does.
# The parts are scripts/check.sh's and those of other workflows; CI runs only those it prints. With
# --worktree it compares the base commit with the working tree instead of HEAD, untracked
# files included, so a change not yet committed counts too: .nightshift/check runs the
# parts it prints for the work in progress.
#
# With --outputs it prints instead the two step outputs CI's jobs are chosen by
# (.github/workflows/changed-parts.yml), each a list separated by spaces: `parts`, the parts
# above, and `jobs`, the jobs that have a part to run, as the parts' job files name them.
#
# With --unlisted it prints instead, on stderr, each file of the working tree that no pattern
# matches, untracked ones included, and where a pattern for it belongs. The docs part runs it.
#
#   scripts/changed-parts.sh [--worktree | --outputs] [base commit]
#   scripts/changed-parts.sh --unlisted
#
# Exits 0 when it prints the parts or --unlisted finds no file, 1 when --unlisted finds one,
# and 2 when it cannot read the changes, or a part or a sample's check-paths is badly declared,
# or, with --outputs, a part to run names no job.
set -euo pipefail
checks="$(dirname "$0")/checks"
# shellcheck source=scripts/checks/lib.sh
. "$checks/lib.sh"
# shellcheck source=scripts/retry.sh
. "$(dirname "$0")/retry.sh"
worktree=false outputs=false unlisted=false
case "${1:-}" in
  --worktree) worktree=true; shift ;;
  --outputs) outputs=true; shift ;;
  --unlisted) unlisted=true; shift ;;
esac
base="${1:-}"

declared="$(parts_in "$checks")"
# A pattern matches what follows its prefix in a file's path, which must start with it.
parts=() patterns=() owners=() prefixes=()
for part in $declared; do
  parts+=("$part")
  while read -r pattern || [ -n "$pattern" ]; do
    [ -z "$pattern" ] || [[ "$pattern" == '#'* ]] && continue
    owners+=("$part") patterns+=("$pattern") prefixes+=("")
  done <"$checks/$part/paths"
done
# The patterns of no part: `all` runs every part, `none` runs none.
while read -r owner pattern || [ -n "$owner" ]; do
  [ -z "$owner" ] || [[ "$owner" == '#'* ]] && continue
  owners+=("$owner") patterns+=("$pattern") prefixes+=("")
done <"$checks/shared-paths.txt"
# Each sample's own patterns, which reach only its own directory.
root="$checks/../.."
for list in "$root"/samples/*/*/check-paths; do
  [ -f "$list" ] || continue
  sample=${list#"$root/"}
  while read -r owner pattern || [ -n "$owner" ]; do
    [ -z "$owner" ] || [[ "$owner" == '#'* ]] && continue
    if [[ " ${parts[*]} " != *" $owner "* ]]; then
      echo "$sample: no part '$owner'" >&2
      exit 2
    fi
    if [ -z "$pattern" ]; then
      echo "$sample: '$owner' has no pattern" >&2
      exit 2
    fi
    owners+=("$owner") patterns+=("$pattern") prefixes+=("${sample%check-paths}")
  done <"$list"
done

# print_parts <part>...: the parts to run, as asked for.
print_parts() {
  if ! "$outputs"; then
    [ $# -eq 0 ] || printf '%s\n' "$@"
    return
  fi
  local part job jobs=""
  for part; do
    # No job would run it, so CI would pass without checking it.
    if [ ! -f "$checks/$part/job" ]; then
      echo "scripts/checks/$part: no job file, so no CI job runs it (scripts/checks/lib.sh)" >&2
      exit 2
    fi
    job="$(cat "$checks/$part/job")"
    [[ " $jobs " == *" $job "* ]] || jobs+=" $job"
  done
  printf 'parts=%s\njobs=%s\n' "$*" "${jobs# }"
}
every() { print_parts "${parts[@]}"; exit 0; }

declare -A run=()
# choose <file>: marks in `run` the owner of each pattern that matches the file, `all` and
# `none` among them; with --unlisted it stops at the first. Fails when none matches.
choose() {
  local i rest found=1
  for i in "${!patterns[@]}"; do
    # A part reads a Markdown file only when its pattern names one.
    if [[ "$1" == *.md && "${owners[$i]}" != @(all|none) && "${patterns[$i]}" != *'\.md'* ]]; then
      continue
    fi
    rest=${1#"${prefixes[$i]}"}
    if [[ "$1" == "${prefixes[$i]}"* && "$rest" =~ ${patterns[$i]} ]]; then
      ! "$unlisted" || return 0
      found=0
      run[${owners[$i]}]=1
    fi
  done
  return "$found"
}

top="$(git rev-parse --show-toplevel)"
if "$unlisted"; then
  # A part's paths and how-to-run.md, and a sample's check-paths, need no pattern: what they
  # run is said below.
  lists='^(scripts/checks/[^/]+/(paths|how-to-run\.md)|samples/[^/]+/[^/]+/check-paths)$'
  missing=()
  while IFS= read -r -d '' file; do
    # A file deleted from the working tree but not yet from the index is not there.
    [ -e "$top/$file" ] || [ -L "$top/$file" ] || continue
    [[ "$file" =~ $lists ]] || choose "$file" || missing+=("$file")
  done < <(git -C "$top" ls-files -z --cached --others --exclude-standard)
  [ ${#missing[@]} -gt 0 ] || exit 0
  printf '%s: no pattern matches it\n' "${missing[@]}" | LC_ALL=C sort >&2
  cat >&2 <<'EOF'
Give each file a pattern (scripts/checks/lib.sh says how): in scripts/checks/<part>/paths of
each part that reads it, in the check-paths of the sample it belongs to
(samples/<platform>/<name>/check-paths), or in scripts/checks/shared-paths.txt, as `none`
when no part reads it.
EOF
  exit 1
fi

[ -n "$base" ] || every

if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
  retry git fetch -q --depth=1 origin "$base" || { echo "changed-parts: cannot fetch the base commit $base from origin" >&2; exit 2; }
fi
if "$worktree"; then
  changed="$(git diff --name-only --no-renames "$base" && git ls-files --others --exclude-standard)" || exit 2
else
  changed="$(git diff --name-only --no-renames "$base" HEAD)" || exit 2
fi

# committed <commit>:<file>: its content there, or nothing when it is not there.
committed() { ! git cat-file -e "$1" 2>/dev/null || git show "$1"; }

unmatched=false
while IFS= read -r file; do
  [ -n "$file" ] || continue
  if [[ "$file" =~ ^scripts/checks/([^/]+)/paths$ ]]; then
    run[${BASH_REMATCH[1]}]=1 run[docs]=1
    continue
  fi
  if [[ "$file" =~ ^scripts/checks/[^/]+/how-to-run\.md$ ]]; then
    run[docs]=1
    continue
  fi
  if [[ "$file" =~ ^samples/[^/]+/[^/]+/check-paths$ ]]; then
    # Each side ends with a newline of its own, so a last line without one stays a line.
    named="$(committed "$base:$file" && echo && { [ ! -f "$top/$file" ] || cat "$top/$file"; })"
    while read -r owner _; do
      [[ -z "$owner" || " ${parts[*]} " != *" $owner "* ]] || run[$owner]=1
    done <<<"$named"
    run[docs]=1
    # The core part refuses a host-test project that has lost its check-paths.
    if [ ! -f "$top/$file" ] && [ -f "$top/${file%check-paths}test/CMakeLists.txt" ]; then
      run[core]=1
    fi
    continue
  fi
  choose "$file" || unmatched=true
done <<<"$changed"
[ -z "${run[all]:-}" ] || every
# A file no pattern matches runs docs, which names it and fails (--unlisted).
! "$unmatched" || run[docs]=1

selected=()
for part in "${parts[@]}"; do
  [ -z "${run[$part]:-}" ] || selected+=("$part")
done
print_parts "${selected[@]}"
