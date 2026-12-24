#!/usr/bin/env bash
# Tests scripts/check-new-base.sh with a gh of its own that answers with a pull request's
# last change of base and the runs of its checks: it fails when the event changes the base and,
# on an edit of the title, when the base changed after the checks last started, and passes when
# they started later, when no base changed and on the events that start the checks. Then it
# checks that the job branch protection requires runs it.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
mkdir "$work/bin"
cat >"$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
# gh api graphql ... --jq <filter>, or gh api <path> --jq <filter>
set -euo pipefail
if [ "$2" = graphql ]; then
  nodes=$CHANGED
  [ "$nodes" != fails ] || { echo "HTTP 403: no access" >&2; exit 1; }
  answer="{\"data\": {\"repository\": {\"pullRequest\": {\"timelineItems\": {\"nodes\": [${nodes:+{\"createdAt\": \"$nodes\"\}}]}}}}}"
else
  [ "$2" = "repos/o/r/actions/workflows/check.yml/runs?event=pull_request&head_sha=abc&per_page=100" ]
  runs=
  for at in $STARTED; do runs+="${runs:+,}{\"created_at\": \"$at\"}"; done
  answer="{\"workflow_runs\": [$runs]}"
fi
jq -r "${@: -1}" <<<"$answer"
EOF
chmod +x "$work/bin/gh"

# check <case> <want exit code> <action> <new base> <base changed at> <checks started at>
check() {
  local status=0 got
  got="$(PATH="$work/bin:$PATH" ACTION=$3 NEW_BASE=$4 CHANGED=$5 STARTED=$6 HEAD=abc REPO=o/r \
    scripts/check-new-base.sh 7 2>&1)" || status=$?
  if [ "$status" != "$2" ] ||
    { [ "$5" != fails ] && [ "$status" != 0 ] && [[ "$got" != *"Close and reopen the pull request"* ]]; }; then
    printf 'FAIL %s: exit %s, want %s, output:\n%s\n' "$1" "$status" "$2" "$got"
    failures=$((failures + 1))
  fi
}
before=2026-12-14T09:00:00Z change=2026-12-14T10:00:00Z after=2026-12-14T11:00:00Z
# The event says the base changed, whatever GitHub's lists hold yet.
check "a change of base" 1 edited main "" "$before"
check "a title edited, the base never changed" 0 edited "" "" "$before"
check "a title edited after a change of base" 1 edited "" "$change" "$before"
check "a title edited once the checks ran again" 0 edited "" "$change" "$after $before"
check "a title edited with no run of the checks" 1 edited "" "$change" ""
check "a title edited when GitHub does not answer" 1 edited "" fails "$before"
for action in opened synchronize reopened ready_for_review; do
  check "$action, which starts the checks" 0 "$action" "" "$change" "$before"
done

# The job runs it on a change of base and on every event that starts the checks, under the
# name branch protection requires, and check.yml runs on the events it takes to start them.
workflow=.github/workflows/closes-unit.yml
for line in '    types: [opened, synchronize, reopened, ready_for_review, edited]' '    name: Closes a unit' \
  '          ACTION: ${{ github.event.action }}' '          NEW_BASE: ${{ github.event.changes.base.ref.from }}' \
  '          HEAD: ${{ github.event.pull_request.head.sha }}' '        run: scripts/check-new-base.sh "$PR"'; do
  grep -qxF -- "$line" "$workflow" || { echo "FAIL $workflow has no line: $line"; failures=$((failures + 1)); }
done
# An edit must not be one of them: GitHub takes a required check from a workflow's newest run,
# where a job with nothing to do is skipped.
if [ "$(sed -n '/^  pull_request:/ { N; p; }' .github/workflows/check.yml)" != $'  pull_request:\n    types: [opened, synchronize, reopened, ready_for_review]' ]; then
  echo "FAIL check.yml does not run on the events of a pull request that start the checks, alone"
  failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
  echo "test-check-new-base: $failures case(s) failed" >&2
  exit 1
fi
echo "check-new-base: every case passes"
