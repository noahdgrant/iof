#!/usr/bin/env bash
# Tests scripts/check-test-pauses.py on a repository made for each case: a pause in a test
# fails it unless a comment gives the reason, and one in the product's own code does not.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/check-test-pauses.py"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

# check <case> <exit code> <file> <content>
check() {
  local repo="$work/$1" code=0 out
  git init -q "$repo"
  mkdir -p "$repo/$(dirname "$3")"
  printf '%s\n' "$4" >"$repo/$3"
  out="$(python3 "$script" "$repo" 2>&1)" || code=$?
  if [ "$code" != "$2" ] || { [ "$2" = 1 ] && ! grep -qF -- "$3:" <<<"$out"; }; then
    echo "test-check-test-pauses: $1: want exit $2, got $code:" >&2
    echo "$out" >&2
    status=1
  fi
}

nap='tokio::time::sleep(ONE).await;'
check rust-test 1 a/tests/one.rs "$nap"
check rust-reason 0 a/tests/one.rs "// pause: the limit is what is tested.
$nap"
check rust-other-comment 1 a/tests/one.rs "// Give it a moment.
$nap"
check rust-reason-of-another 1 a/tests/one.rs "// pause: the limit is what is tested.
$nap
$nap"
check rust-unit-test 1 a/src/lib.rs "#[cfg(test)]
mod tests {
    $nap
}"
check rust-product 0 a/src/lib.rs "$nap"
check rust-clock-paused 0 a/tests/one.rs "#[tokio::test(start_paused = true)]
async fn one() { $nap }"
check rust-clock-of-another 1 a/tests/one.rs "#[tokio::test(start_paused = true)]
async fn one() { $nap }
#[tokio::test]
async fn two() { $nap }"
check python-browser 1 tests/ui/test_one.py 'page.wait_for_timeout(200)'
check python-reason 0 tests/ui/test_one.py '# pause: only time shows that nothing follows.
page.wait_for_timeout(200)'
check python-tool 0 scripts/one.py 'time.sleep(1)'
check shell-line 1 scripts/test-one.sh '  sleep 3'
check shell-after-another 1 scripts/test-one.sh 'kill 1; sleep 1'
check shell-loop 1 scripts/test-one.sh 'until ready; do sleep 0.1; done'
check shell-background 0 scripts/test-one.sh 'sleep 60 &'
check shell-tool 0 scripts/one.sh 'sleep 3'
[ "$status" = 0 ] && echo "test-check-test-pauses: passed"
exit "$status"
