#!/usr/bin/env bash
# Tests scripts/changed-parts.sh, which tells CI which parts of the checks a change
# request runs: in a repository made for each case, a change to the files of one part
# runs that part alone, a change to a file the parts share runs the parts that read it,
# and a change to how the checks are chosen, to a workflow or to a file no part lists
# runs every part, as a push does. The parts it knows are scripts/check.sh's and Fuzz.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/changed-parts.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
every="$(scripts/check.sh --list; echo fuzz)"

# expect <case> <want> <got>
expect() {
  if [ "$2" != "$3" ]; then
    printf '%s: expected\n%s\ngot\n%s\n' "$1" "$2" "$3"
    failures=$((failures + 1))
  fi
}

# A repository with one commit, the base, which a case changes.
git init -q "$work/origin"
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q --allow-empty -m base
base="$(git -C "$work/origin" rev-parse HEAD)"

# case <name> <want, one part per line> <changed file>...
case_() {
  local name=$1 want=$2 repo="$work/$1"
  shift 2
  git clone -q "$work/origin" "$repo"
  for file in "$@"; do
    mkdir -p "$repo/$(dirname "$file")"
    echo changed >"$repo/$file"
  done
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m change
  expect "$name" "$want" "$(cd "$repo" && "$script" "$base")"
}

case_ one-part 'protocol' scripts/test-check-schema.sh
case_ leshan $'leshan\nend-to-end' connectors/leshan/pom.xml
case_ documents-only 'docs' research/notes.md README.md
case_ python-example $'conformance\npython-example' connectors/python-example/adapter.py
case_ server $'server\nconformance\nearlier-connectors\nmqtt-example\nimage\nend-to-end' \
  server/iof-server/src/main.rs
case_ fuzz-target $'core\nzephyr\nend-to-end\nfuzz' agent/fuzz/flag_set_fuzz.c
case_ fuzz-script 'fuzz' scripts/fuzz.sh
case_ protocol $'protocol\ncore\nzephyr\nserver\nconformance\nearlier-connectors\nmqtt-example\nend-to-end\nfuzz' \
  protocol/vectors/flag-set/new.cbor
case_ connector-tests $'conformance\nearlier-connectors\nmqtt-example' connectors/conformance/tests/suite.rs
case_ check-script "$every" scripts/check.sh research/notes.md
case_ path-list "$every" scripts/check-paths.txt
case_ workflow "$every" .github/workflows/fuzz.yml
case_ unlisted-file "$every" connectors/leshan/pom.xml some/new/file

# A push names no base commit: every part runs.
expect push "$every" "$(cd "$work/origin" && "$script" "")"

# No change: no part runs.
expect no-change "" "$(cd "$work/origin" && "$script" "$base")"

# A shallow clone, as CI's checkout makes, fetches the base it lacks.
git -C "$work/origin" config uploadpack.allowAnySHA1InWant true
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q --allow-empty -m next
mkdir -p "$work/origin/docs" && echo changed >"$work/origin/docs/x.md"
git -C "$work/origin" add -A
git -C "$work/origin" -c user.name=t -c user.email=t@t commit -q -m change
git clone -q --depth=1 "file://$work/origin" "$work/shallow"
expect shallow-clone 'docs' "$(cd "$work/shallow" && "$script" "$base" 2>/dev/null)"

# A base commit that origin does not have: it cannot tell, so it fails rather than run
# nothing.
status=0
(cd "$work/shallow" && "$script" 0000000000000000000000000000000000000001 >/dev/null 2>&1) || status=$?
expect unknown-base 2 "$status"

# scripts/check.sh refuses a part it does not have.
status=0
scripts/check.sh no-such-part >/dev/null 2>&1 || status=$?
expect unknown-part 2 "$status"

if [ "$failures" -ne 0 ]; then
  echo "test-changed-parts: $failures case(s) failed" >&2
  exit 1
fi
echo "changed-parts: every case passes"
