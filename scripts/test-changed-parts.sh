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

# parts <name> <changed file>...: the parts a change to those files runs, in a clone
# named <name>.
parts() {
  local repo="$work/$1"
  shift
  git clone -q "$work/origin" "$repo"
  for file in "$@"; do
    mkdir -p "$repo/$(dirname "$file")"
    echo changed >"$repo/$file"
  done
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m change
  (cd "$repo" && "$script" "$base")
}

# case <name> <want, one part per line> <changed file>...
case_() {
  local name=$1 want=$2
  shift 2
  expect "$name" "$want" "$(parts "$name" "$@")"
}

# worktree <name> <want> <committed file> <changed file> <untracked file>: with --worktree,
# a change not yet committed and a new file count, beside the committed one.
worktree() {
  local repo="$work/$1"
  git clone -q "$work/origin" "$repo"
  mkdir -p "$repo/$(dirname "$3")" "$repo/$(dirname "$4")" "$repo/$(dirname "$5")"
  echo committed >"$repo/$3"
  echo committed >"$repo/$4"
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m change
  echo changed >>"$repo/$4"
  echo new >"$repo/$5"
  expect "$1" "$2" "$(cd "$repo" && "$script" --worktree "$base")"
}

case_ one-part 'protocol' scripts/test-check-schema.sh
case_ leshan $'leshan\nend-to-end' connectors/leshan/src/main/java/dev/iof/connector/leshan/IofClient.java
# A manifest carries the release version, which the docs part checks.
case_ manifest $'docs\nleshan\nend-to-end' connectors/leshan/pom.xml
case_ phone 'phone' connectors/phone/src/main/java/dev/iof/connector/phone/Store.java
# The phone gateway builds with Leshan's Maven wrapper.
case_ shared-wrapper $'phone\nleshan\nend-to-end' connectors/leshan/mvnw
case_ documents-only 'docs' research/notes.md README.md
case_ python-example $'conformance\npython-example\nend-to-end' connectors/python-example/adapter.py
case_ serial-example $'conformance\npython-example\nend-to-end' connectors/serial-example/adapter.py
case_ server $'server\nconformance\nearlier-connectors\nmqtt-example\nble-gateway\nphone\nimage\nend-to-end' \
  server/iof-server/src/main.rs
case_ fuzz-target $'core\nzephyr\nend-to-end\nfuzz' agent/fuzz/flag_set_fuzz.c
case_ fuzz-script 'fuzz' scripts/fuzz.sh
case_ rust-agent $'core\nrust-agent\nzephyr\nend-to-end' agent/rust/iof-agent/src/lib.rs
case_ agent-core $'core\nrust-agent\nzephyr\nesp-idf\nend-to-end\nfuzz' agent/core/src/iof.c
# The ESP-IDF component builds the chip layer and the FreeRTOS transport as they are.
case_ esp-idf-layer $'core\nzephyr\nesp-idf\nend-to-end' agent/ports/esp-idf/iof/src/esp_idf_port.c
case_ esp-idf-chip $'core\nzephyr\nesp-idf\nend-to-end' agent/ports/chip/src/chip.c
case_ doc-links 'docs' scripts/doc-links.py
# scripts/check-zephyr.sh builds the end-to-end device for the board of the hardware tests.
case_ end-to-end-device $'zephyr\nend-to-end' tests/end-to-end/device/prj.conf
case_ end-to-end-serial-device $'zephyr\nend-to-end' tests/end-to-end/serial-device/prj.conf
# The end-to-end tests on native_sim and on the board share their library.
case_ end-to-end-lib $'docs\nend-to-end' scripts/end-to-end-lib.sh
worktree worktree $'docs\nprotocol\nleshan\nend-to-end' README.md scripts/test-check-schema.sh \
  connectors/leshan/src/main/java/dev/iof/connector/leshan/New.java
case_ protocol $'protocol\ncore\nrust-agent\nzephyr\nesp-idf\nserver\nconformance\nearlier-connectors\nmqtt-example\nble-gateway\nphone\nend-to-end\nfuzz' \
  protocol/vectors/flag-set/new.cbor
case_ connector-tests $'conformance\nearlier-connectors\nmqtt-example\nble-gateway\nphone' connectors/conformance/tests/suite.rs
case_ check-script "$every" scripts/check.sh research/notes.md
case_ path-list "$every" scripts/check-paths.txt
case_ workflow "$every" .github/workflows/fuzz.yml
# A file no part reads (owner `none`) runs no part alone, and only the other file's part
# beside a file of another part.
case_ none-only '' .claude/settings.json .nightshift/nightshift.toml
case_ none-with-part 'protocol' .claude/hooks/x.sh scripts/test-check-schema.sh
case_ unlisted-file "$every" connectors/leshan/pom.xml some/new/file

# Every file a document links to that is not a document runs the docs part, whose link
# check reads it. A directory is left out, as it goes only with the documents in it.
links="$(scripts/doc-links.py | cut -f3 | sort -u)"
while IFS= read -r target; do
  [ -f "$target" ] && [ "${target%.md}" = "$target" ] || continue
  got="$(parts "link-$(echo "$target" | tr / -)" "$target")"
  grep -qx docs <<<"$got" || expect "link to $target" "docs among the parts" "$got"
done <<<"$links"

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

# The Check job leaves a part another job runs out of the parts it passes scripts/check.sh;
# it sets an IOF_*_CHECKED_ELSEWHERE variable only for a part it still runs in part, and
# only one that scripts/check.sh reads.
names() { grep -oE 'IOF_[A-Z_]+_CHECKED_ELSEWHERE' "$1" | sort -u; }
expect checked-elsewhere "$(names scripts/check.sh)" "$(names .github/workflows/check.yml)"

# scripts/check.sh refuses a part it does not have.
status=0
scripts/check.sh no-such-part >/dev/null 2>&1 || status=$?
expect unknown-part 2 "$status"

if [ "$failures" -ne 0 ]; then
  echo "test-changed-parts: $failures case(s) failed" >&2
  exit 1
fi
echo "changed-parts: every case passes"
