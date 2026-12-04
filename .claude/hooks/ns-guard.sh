#!/usr/bin/env bash
# PreToolUse hook for Bash. Turns three rules of the ns-supervise skill into checks:
# - never close an ns change request (head branch ns/<unit>) by hand;
# - never push to an ns/<unit> branch by hand (`ns run <unit>` brings its change request up to date);
# - a change request labeled needs-human-merge is merged only when the person says so.
# Reads the hook input on stdin. Prints a permission decision, or nothing to let the command run.
set -u
command=$(jq -r '.tool_input.command // empty')
[ -n "$command" ] || exit 0

decide() { # decision reason
  jq -nc --arg d "$1" --arg r "$2" \
    '{hookSpecificOutput:{hookEventName:"PreToolUse",permissionDecision:$d,permissionDecisionReason:$r}}'
  exit 0
}

# The change request a `gh pr <verb>` names: its number, URL or branch, or the current branch's.
pr_arg() { # verb
  sed -nE "s/.*gh pr $1[[:space:]]+([^-[:space:]][^[:space:];&|]*).*/\1/p" <<<"$command" | head -1
}

if grep -qE '(^|[;&|[:space:]])gh pr close([[:space:]]|$)' <<<"$command"; then
  head=$(gh pr view $(pr_arg close) --json headRefName --jq .headRefName 2>/dev/null || true)
  case "$head" in
    ns/*) decide deny "This closes the change request of an ns unit ($head). Closing one by hand leaves the unit stuck. Redo the unit with \`ns run <unit>\` or \`ns run <unit> --fresh\` instead." ;;
  esac
fi

# The arguments of each `git push` in the command, up to the end of its own command.
pushes=$(grep -oE '(^|[;&|[:space:]])git push([[:space:]][^;&|]*)?' <<<"$command" | sed -E 's/^[;&|[:space:]]?git push//')
if [ -n "$pushes" ] || grep -qE '(^|[;&|[:space:]])git push$' <<<"$command"; then
  # A refspec naming ns/..., or a push with no refspec from an ns/... branch.
  if grep -qE '(^|[[:space:]:+])(refs/heads/)?ns/[^[:space:]]+' <<<"$pushes" \
    || { [[ "$(git branch --show-current 2>/dev/null)" == ns/* ]] \
         && { grep -qvE '^[[:space:]]*(-[^[:space:]]+[[:space:]]+)*[^-[:space:]][^[:space:]]*[[:space:]]+[^-[:space:]]' <<<"${pushes:- }" \
              || grep -qE '[[:space:]]\+?HEAD([[:space:]]|$)' <<<"$pushes"; }; }; then
    decide deny "This pushes to an ns/<unit> branch by hand. ns then finds its change request at a commit its workspace does not hold and stops. Bring a done unit's change request up to date with \`ns run <unit>\`; resume any other unit with \`ns run <unit>\`."
  fi
fi

if grep -qE '(^|[;&|[:space:]])gh pr merge([[:space:]]|$)' <<<"$command"; then
  labels=$(gh pr view $(pr_arg merge) --json labels --jq '[.labels[].name] | join(",")' 2>/dev/null || true)
  case ",$labels," in
    *,needs-human-merge,*) decide ask "This change request is labeled needs-human-merge: merge it only when the person has said to, in this conversation." ;;
  esac
fi
exit 0
