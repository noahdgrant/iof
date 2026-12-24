#!/usr/bin/env bash
# Tests scripts/wait-for-checks.sh with a stand-in for gh, which answers a line of a file for
# each call.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cat >"$work/gh" <<'EOF'
#!/usr/bin/env bash
answer="$(head -n 1 "$ANSWERS")"
sed -i 1d "$ANSWERS"
[ "$answer" != error ] || exit 1
echo "$answer"
EOF
chmod +x "$work/gh"
failures=0
# check <case> <want exit code> <gh's answers, one a line>
check() {
  local code=0 out
  printf '%s\n' "$3" >"$work/answers"
  out="$(ANSWERS="$work/answers" PATH="$work:$PATH" IOF_WAIT_SECONDS=0 IOF_WAIT_TRIES=4 \
    scripts/wait-for-checks.sh o/r abc 2>&1)" || code=$?
  [ "$code" = "$2" ] || { echo "FAIL $1: exit $code, not $2: $out"; failures=$((failures + 1)); }
}
check "passed" 0 'completed success'
check "passed after a wait and a failed request" 0 $'\nerror\nin_progress null\ncompleted success'
check "failed" 1 'completed failure'
check "cancelled" 1 'completed cancelled'
check "never ends" 1 $'queued null\nqueued null\nqueued null\nqueued null\ncompleted success'
[ "$failures" = 0 ] || exit 1
echo "wait-for-checks: every case passes"
