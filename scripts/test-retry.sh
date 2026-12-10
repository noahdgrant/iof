#!/usr/bin/env bash
# Tests scripts/retry.sh with a command that fails a given number of times, saying a given
# error on stderr, and then works: each kind of failure that can pass is tried again, and
# any other fails at once. The wait between tries is set to nothing.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
export IOF_RETRY_WAIT=0

# flaky: fails the first $FAILS calls, saying $ERROR on stderr and exiting $CODE (1), then
# prints "fetched" on stdout. Each call adds a line to $CALLS.
cat >"$work/flaky" <<'SH'
#!/usr/bin/env bash
echo call >>"$CALLS"
if [ "$(wc -l <"$CALLS")" -le "$FAILS" ]; then
  printf '%s\n' "$ERROR" >&2
  exit "${CODE:-1}"
fi
echo fetched
SH
chmod +x "$work/flaky"

# run <fails> <error> [<variable>=<value>...]: scripts/retry.sh on flaky; sets out, err,
# code and calls.
run() {
  local fails=$1 error=$2
  shift 2
  : >"$work/calls"
  code=0
  env CALLS="$work/calls" FAILS="$fails" ERROR="$error" "$@" \
    scripts/retry.sh "$work/flaky" >"$work/out" 2>"$work/err" || code=$?
  out="$(cat "$work/out")"
  err="$(cat "$work/err")"
  calls="$(wc -l <"$work/calls")"
}
fail() { echo "test-retry: $1" >&2; echo "$err" >&2; status=1; }

# Each failure that can pass, as a tool says it, is tried again.
passing=(
  "curl: (6) Could not resolve host: github.com"
  "curl: (7) Failed to connect to github.com port 443 after 3 ms: Couldn't connect to server"
  "curl: (28) Operation timed out after 30000 milliseconds"
  "curl: (56) Recv failure: Connection reset by peer"
  "curl: (22) The requested URL returned error: 503"
  "fatal: unable to access 'https://github.com/x/y.git/': The requested URL returned error: 502"
  "error: RPC failed; HTTP 504 curl 22 The requested URL returned error: 504"
  "fatal: early EOF"
  "ERROR 503: Service Unavailable."
  "  [429] Too Many Requests"
  "failed to get successful HTTP response from \`https://index.crates.io/x\`, got 500"
  "Error response from daemon: toomanyrequests: You have reached your pull rate limit."
  "Error response from daemon: Get \"https://registry-1.docker.io/v2/\": net/http: TLS handshake timeout"
  "ERROR: failed to solve: unexpected status from HEAD request: 502 Bad Gateway"
  "  < HTTP/2 504"
  "    status_string: \"Timeout was reached\""
  "Caused by ResponseError('too many 503 error responses')"
  "Error: getaddrinfo EAI_AGAIN playwright.azureedge.net"
)
for error in "${passing[@]}"; do
  run 2 "$error"
  [ "$code" = 0 ] || fail "'$error' twice: exit $code, want 0"
  [ "$calls" = 3 ] || fail "'$error' twice: $calls calls, want 3"
  [ "$out" = fetched ] || fail "'$error' twice: stdout '$out', want only the command's"
  grep -qF "$error" <<<"$err" || fail "'$error' twice: the command's stderr is not shown"
  grep -q "try 1 of 4 failed" <<<"$err" || fail "'$error' twice: the failure is not said"
done

# Any other failure fails at once, with the command's exit status.
permanent=(
  "curl: (22) The requested URL returned error: 404"
  "fatal: repository 'https://github.com/x/y.git/' not found"
  "ERROR 404: Not Found."
  "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403"
  "checksum mismatch: want 6f08, got 1a2b"
  "error: could not compile \`iof-server\`"
  ""
)
for error in "${permanent[@]}"; do
  run 1 "$error" CODE=22
  [ "$code" = 22 ] || fail "'$error': exit $code, want 22"
  [ "$calls" = 1 ] || fail "'$error': $calls calls, want 1"
  if grep -q "trying again" <<<"$err"; then fail "'$error': tried again"; fi
done

# A failure that can pass and stays: four tries, then the last one's exit status.
run 99 "curl: (7) Connection refused" CODE=7
[ "$code" = 7 ] || fail "a refusal that stays: exit $code, want 7"
[ "$calls" = 4 ] || fail "a refusal that stays: $calls calls, want 4"
grep -q "gave up after 4 tries" <<<"$err" || fail "a refusal that stays: it did not say it gave up"

# IOF_RETRY_TRIES sets the tries.
run 99 "fatal: early EOF" IOF_RETRY_TRIES=2
[ "$calls" = 2 ] || fail "IOF_RETRY_TRIES=2: $calls calls, want 2"

# The wait doubles from IOF_RETRY_WAIT: a sleep that only says how long it would sleep.
mkdir "$work/bin"
printf '#!/bin/sh\necho "slept $1" >>"%s"\n' "$work/slept" >"$work/bin/sleep"
chmod +x "$work/bin/sleep"
run 3 "fatal: early EOF" IOF_RETRY_WAIT=5 PATH="$work/bin:$PATH"
[ "$(tr '\n' ' ' <"$work/slept")" = "slept 5 slept 10 slept 20 " ] ||
  fail "the waits were $(tr '\n' ' ' <"$work/slept"), want 5, 10 and 20"

# Sourced, it runs the caller's own functions, and returns their status.
code=0
out="$(
  # shellcheck source=scripts/retry.sh
  . scripts/retry.sh
  # Each try runs in a subshell of its own, so the count is kept in a file.
  step() {
    echo try >>"$work/steps"
    [ "$(wc -l <"$work/steps")" -ge 2 ] || { echo "fatal: early EOF" >&2; return 1; }
    echo "step $(wc -l <"$work/steps")"
  }
  retry step 2>/dev/null
)" || code=$?
[ "$code" = 0 ] && [ "$out" = "step 2" ] || fail "a function: exit $code, stdout '$out', want 0 and 'step 2'"

code=0
(. scripts/retry.sh && retry false 2>/dev/null) || code=$?
[ "$code" = 1 ] || fail "a function that fails with nothing said: exit $code, want 1"

code=0
scripts/retry.sh 2>/dev/null || code=$?
[ "$code" = 2 ] || fail "no command: exit $code, want 2"

[ "$status" != 0 ] || echo "retry: tries again each failure that can pass, and no other"
exit "$status"
