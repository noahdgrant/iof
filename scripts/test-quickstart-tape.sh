#!/usr/bin/env bash
# Tests scripts/quickstart-tape.py, which makes the README's recording from the
# quickstart's own commands: what it types, what it waits to see, and that it fails rather
# than record something else when the guide loses a command, and that the recording,
# docs/assets/quickstart.gif, was made from the guide's commands as they are now. It needs
# no Docker.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "test-quickstart-tape: $1" >&2; exit 1; }
has() { grep -qxF -- "$2" "$work/out/$1" || fail "$1 lacks the line: $2"; }

cat >"$work/guide.md" <<'EOF'
<!-- guide-test: then expect_greeting "colour: red" -->
```sh
docker compose -f q.yaml up --wait
```
<!-- guide-test: skip, it follows the log -->
```sh
docker compose -f q.yaml logs --follow
```
<!-- guide-test: then expect_greeting "colour: blue" -->
```sh
iof() { docker compose -f q.yaml exec -T q iof "$@"; }
iof flag create paint
iof flag list
iof flag set paint on
```
<!-- guide-test: then expect_report confirmed -->
```sh
iof device show d-1
```
<!-- guide-test: then expect_greeting "colour: green" && expect_report off -->
```sh
iof flag set paint off
```
EOF
mkdir "$work/out"
scripts/quickstart-tape.py "$work/guide.md" "$work/out"

has up.sh 'docker compose -f q.yaml up --wait'
has setup.sh "tmux send-keys -t recording:0.0 -l -- 'docker compose -f q.yaml logs --follow'"
has setup.sh "tmux send-keys -t recording:0.1 -l -- 'iof() { docker compose -f q.yaml exec -T q iof \"\$@\"; }'"
grep -E '^(Type|Wait)' "$work/out/quickstart.tape" >"$work/typed"
diff "$work/typed" - <<'EOF' || fail "the tape does not type and wait for what the guide says"
Type `tmux attach -t recording`
Wait+Screen /── you/
Type `iof flag create paint`
Wait+Screen /"name": "paint"/
Type `iof flag list`
Type `iof flag set paint on`
Wait+Screen /colour: blue/
Type `iof device show d-1 | grep -E '"(name|pending|state)"'`
Wait+Screen /"state": "confirmed"/
EOF

# Each thing the recording needs from the guide, taken away.
for gone in ' up ' 'logs --follow' '^iof() ' 'flag set paint on' 'device show' \
  'colour: blue' expect_report; do
  grep -v -- "$gone" "$work/guide.md" >"$work/broken.md"
  if scripts/quickstart-tape.py "$work/broken.md" "$work/out" 2>"$work/err"; then
    fail "it made a tape from a guide without: $gone"
  fi
  grep -q '^quickstart-tape: .*broken\.md has no ' "$work/err" ||
    fail "without $gone it did not say what is missing: $(cat "$work/err")"
done

# The quickstart itself still has everything the recording needs, and the recording shows
# its commands as they are now: the quickstart part runs them.
scripts/quickstart-tape.py docs/quickstart.md "$work/out"
diff docs/assets/quickstart.tape "$work/out/quickstart.tape" >&2 ||
  fail "docs/assets/quickstart.gif shows commands docs/quickstart.md no longer has: record it again with scripts/record-quickstart.sh (docs/release.md#re-record-the-readmes-recording)"
echo "quickstart-tape: the recording follows the quickstart's commands"
