#!/usr/bin/env bash
# Prints the parts of the checks a change request runs, one per line, in their order: each
# part declared under scripts/checks/ with a pattern in its paths file that matches a file
# changed between the base commit and HEAD, and no pattern of its own that leaves the file
# out, or a pattern for it in a sample's check-paths file (scripts/checks/lib.sh, which also
# says what a Markdown file runs). A file of a part's own directory runs that part and docs,
# which checks how a part is declared, and its how-to-run.md runs docs alone, which checks its
# links. A changed sample's check-paths runs no pattern's parts: it runs the parts it names
# before and after the change, and docs, which checks the lists. A file an `all` pattern of
# scripts/checks/shared-paths.txt matches runs every part, and so does no base commit, as on a
# push, or one the changes cannot be read from, which it says on stderr. A file no pattern
# matches runs docs alone, which fails naming it (--unlisted below), so that a file added or
# moved without a pattern fails fast.
# It fetches the base commit from origin when the clone lacks it, as a shallow one does.
# The parts are scripts/check.sh's and those of other workflows; CI runs only those it prints. With
# --worktree it compares the base commit with the working tree instead of HEAD, untracked
# files included, so a change not yet committed counts too: .nightshift/check runs the
# parts it prints for the work in progress.
#
# With --outputs it prints instead the two step outputs CI's jobs are chosen by
# (.github/workflows/changed-parts.yml), each a list separated by spaces: `parts`, the parts
# above, and `jobs`, the jobs that have a part to run, as the parts' job files name them. It
# then takes the pull request's head commit, or nothing on a push, and not a base: CI checks
# out the merge of that head into the base branch, and the changes are those between the
# merge's first parent, the base branch as it was merged into, and the merge. They are the
# pull request's alone however far the branch is behind, and the same when an old run is run
# again. When HEAD is not the merge of that head, every part runs. Release-please's release
# change request, named by HEAD_REF and HEAD_REPO, runs docs alone.
#
# With --unlisted it prints instead, on stderr, each file of the working tree that no pattern
# matches, untracked ones included, and where a pattern for it belongs. The docs part runs it.
#
# With --readers it reads paths from stdin, each ended by a NUL, which need not exist, and prints
# for each `<owner><TAB><path>`, ended by a NUL, for every owner of a pattern that matches it: a
# part, `all` or `none`. scripts/check-path-edges.py checks the lists against the code with it.
#
# With --reads it prints instead, each ended by a NUL, the files of the working tree, untracked
# ones included, that can decide the part's result (scripts/part-fingerprint.sh): those its
# patterns match, whatever Markdown files they name, those a pattern of its reads file matches
# (scripts/checks/lib.sh), though a ! pattern leaves them out, those `all` matches, and its own
# directory.
#
#   scripts/changed-parts.sh [--worktree] [base commit]
#   scripts/changed-parts.sh --outputs [pull request's head commit]
#   scripts/changed-parts.sh --unlisted
#   scripts/changed-parts.sh --readers <paths
#   scripts/changed-parts.sh --reads <part>
#
# It takes every file name from git ended by a NUL (-z): without it git quotes a name with a
# character that is not ASCII, a quote, a backslash or a control character, which then matches
# no pattern, and a name can hold a newline.
#
# Exits 0 when it prints the parts or --unlisted finds no file, 1 when --unlisted finds one,
# and 2 when a part or a sample's check-paths is badly declared, or, with --outputs, a part
# to run names no job.
set -euo pipefail
# A file name is bytes, which need not be valid in any other locale, where . does not match them.
export LC_ALL=C
checks="$(dirname "$0")/checks"
# shellcheck source=scripts/checks/lib.sh
. "$checks/lib.sh"
# shellcheck source=scripts/retry.sh
. "$(dirname "$0")/retry.sh"
worktree=false outputs=false unlisted=false readers=false reads=""
case "${1:-}" in
  --worktree) worktree=true; shift ;;
  --outputs) outputs=true; shift ;;
  --unlisted) unlisted=true; shift ;;
  --readers) readers=true; shift ;;
  --reads) reads="${2:?usage: scripts/changed-parts.sh --reads <part>}"; shift 2 ;;
esac
base="${1:-}"

declared="$(parts_in "$checks")"
# A pattern matches what follows its prefix in a file's path, which must start with it. A
# pattern that starts with ! leaves out of its part the files it matches, whatever the part's
# other patterns match: those are the part's `unread` ones.
parts=() patterns=() owners=() prefixes=() unread=() unread_owners=() unread_prefixes=()
for part in $declared; do
  parts+=("$part")
  while read -r pattern || [ -n "$pattern" ]; do
    [ -z "$pattern" ] || [[ "$pattern" == '#'* ]] && continue
    if [[ "$pattern" == '!'* ]]; then
      unread_owners+=("$part") unread+=("${pattern#!}") unread_prefixes+=("")
      continue
    fi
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
    if [[ "$pattern" == '!'* ]]; then
      unread_owners+=("$owner") unread+=("${pattern#!}") unread_prefixes+=("${sample%check-paths}")
      continue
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

# leaves_out <part> <file>: a pattern of the part leaves the file out of it.
leaves_out() {
  local j rest
  for j in "${!unread[@]}"; do
    [[ "${unread_owners[$j]}" == "$1" && "$2" == "${unread_prefixes[$j]}"* ]] || continue
    rest=${2#"${unread_prefixes[$j]}"}
    [[ "$rest" =~ ${unread[$j]} ]] && return 0
  done
  return 1
}

declare -A run=()
# choose <file>: marks in `run` the owner of each pattern that matches the file, `all` and
# `none` among them; with --unlisted and --reads it stops at the first. Fails when none matches.
choose() {
  local i rest found=1
  for i in "${!patterns[@]}"; do
    # A part reads a Markdown file only when its pattern names one. --reads takes any, as a
    # build can read one no pattern names.
    if [[ -z "$reads" && "$1" == *.md && "${owners[$i]}" != @(all|none) && "${patterns[$i]}" != *'\.md'* ]]; then
      continue
    fi
    rest=${1#"${prefixes[$i]}"}
    if [[ "$1" == "${prefixes[$i]}"* && "$rest" =~ ${patterns[$i]} ]] &&
      ! leaves_out "${owners[$i]}" "$1"; then
      if "$unlisted" || [ -n "$reads" ]; then return 0; fi
      found=0
      run[${owners[$i]}]=1
    fi
  done
  return "$found"
}

# What git lists goes through a file: a variable holds no NUL, and a process substitution hides
# that git failed.
listed="$(mktemp)"
trap 'rm -f "$listed"' EXIT

if [ -n "$reads" ]; then
  if [[ " ${parts[*]} " != *" $reads "* ]]; then
    echo "scripts/changed-parts.sh: no part '$reads'" >&2
    exit 2
  fi
  # Only the part's patterns and the `all` ones count here, so a file is matched against few.
  # Those of its reads file go first, with an owner that no ! pattern has.
  all_owners=("${owners[@]}") all_patterns=("${patterns[@]}") all_prefixes=("${prefixes[@]}")
  owners=() patterns=() prefixes=()
  if [ -f "$checks/$reads/reads" ]; then
    while read -r pattern || [ -n "$pattern" ]; do
      [ -z "$pattern" ] || [[ "$pattern" == '#'* ]] && continue
      owners+=(reads) patterns+=("$pattern") prefixes+=("")
    done <"$checks/$reads/reads"
  fi
  for i in "${!all_patterns[@]}"; do
    [[ "${all_owners[$i]}" == "$reads" || "${all_owners[$i]}" == all ]] || continue
    owners+=("${all_owners[$i]}") patterns+=("${all_patterns[$i]}") prefixes+=("${all_prefixes[$i]}")
  done
  cd "$(git rev-parse --show-toplevel)"
  git ls-files -z --cached --others --exclude-standard --deduplicate >"$listed"
  while IFS= read -r -d '' file; do
    # A file deleted from the working tree but not yet from the index is not there.
    [ -e "$file" ] || [ -L "$file" ] || continue
    if [[ "$file" == "scripts/checks/$reads/"* ]] || choose "$file"; then printf '%s\0' "$file"; fi
  done <"$listed"
  exit 0
fi

if "$readers"; then
  while IFS= read -r -d '' file; do
    run=()
    choose "$file" || true
    for owner in "${!run[@]}"; do printf '%s\t%s\0' "$owner" "$file"; done
  done
  exit 0
fi

top="$(git rev-parse --show-toplevel)"
if "$unlisted"; then
  # The files of a part's directory, and a sample's check-paths, need no pattern: what they
  # run is said below.
  lists='^(scripts/checks/[^/]+/.+|samples/[^/]+/[^/]+/check-paths)$'
  missing=()
  git -C "$top" ls-files -z --cached --others --exclude-standard >"$listed"
  while IFS= read -r -d '' file; do
    # A file deleted from the working tree but not yet from the index is not there.
    [ -e "$top/$file" ] || [ -L "$top/$file" ] || continue
    [[ "$file" =~ $lists ]] || choose "$file" || missing+=("$file")
  done <"$listed"
  [ ${#missing[@]} -gt 0 ] || exit 0
  # A name with a control character is quoted, so that each file stays a line of its own.
  for i in "${!missing[@]}"; do
    [[ "${missing[$i]}" != *[[:cntrl:]]* ]] || printf -v "missing[$i]" %q "${missing[$i]}"
  done
  printf '%s: no pattern matches it\n' "${missing[@]}" | sort >&2
  cat >&2 <<'EOF'
Give each file a pattern (scripts/checks/lib.sh says how): in scripts/checks/<part>/paths of
each part that reads it, in the check-paths of the sample it belongs to
(samples/<platform>/<name>/check-paths), or in scripts/checks/shared-paths.txt, as `none`
when no part reads it.
EOF
  exit 1
fi

[ -n "$base" ] || every

# cannot_tell <why>: every part runs, as any of them may be one the change concerns.
cannot_tell() { echo "changed-parts: $1, so every part runs" >&2; every; }

if "$outputs"; then
  # Release-please's release change request changes only versions and the changelog, and the
  # push to main that made it ran every part. It runs docs alone, which checks that the release
  # moved every pinned version (scripts/check-skills.py, scripts/check-release-version.py).
  if [[ "${HEAD_REF:-}" == release-please--branches--* && -n "${HEAD_REPO:-}" &&
    "${HEAD_REPO:-}" == "${GITHUB_REPOSITORY:-}" ]]; then
    print_parts docs
    exit 0
  fi
  # The parents as the commit itself names them: git leaves out those a shallow clone lacks.
  head="$base"
  mapfile -t parents < <(git cat-file commit HEAD | sed -n '/^$/q; s/^parent //p')
  if [ ${#parents[@]} -ne 2 ] || [ "${parents[1]}" != "$head" ]; then
    cannot_tell "HEAD is not the merge of the pull request's head $head"
  fi
  base="${parents[0]}"
fi
if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
  retry git fetch -q --depth=1 origin "$base" || cannot_tell "cannot fetch the base commit $base from origin"
fi
if "$worktree"; then
  { git diff -z --name-only --no-renames "$base" && git ls-files -z --others --exclude-standard; } >"$listed" ||
    cannot_tell "cannot read the changes since $base"
else
  git diff -z --name-only --no-renames "$base" HEAD >"$listed" || cannot_tell "cannot read the changes since $base"
fi

# committed <commit>:<file>: its content there, or nothing when it is not there.
committed() { ! git cat-file -e "$1" 2>/dev/null || git show "$1"; }

unmatched=false
while IFS= read -r -d '' file; do
  # A part's own files: its run script, its paths and the rest of its declaration. A part
  # that is gone has none to run.
  if [[ "$file" =~ ^scripts/checks/([^/]+)/(.+)$ ]]; then
    [ "${BASH_REMATCH[2]}" = how-to-run.md ] || run[${BASH_REMATCH[1]}]=1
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
    continue
  fi
  choose "$file" || unmatched=true
done <"$listed"
[ -z "${run[all]:-}" ] || every
# A file no pattern matches runs docs, which names it and fails (--unlisted).
! "$unmatched" || run[docs]=1

selected=()
for part in "${parts[@]}"; do
  [ -z "${run[$part]:-}" ] || selected+=("$part")
done
print_parts "${selected[@]}"
