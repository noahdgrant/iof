#!/usr/bin/env bash
# Tests scripts/check-path-edges.py, which checks the parts' lists of patterns against the
# code: in a repository made for each case, with parts of its own, an edge the code shows
# fails, naming the file, the part and the pattern that belongs there, until the part's list
# has a pattern for it; a part that reads only some files of a directory, or that leaves a
# file out, is not held to what the rest reads; and what the code cannot show for certain,
# such as a step that runs only under a condition, is no edge. A pattern that matches no file
# fails, naming the list and the line.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# repo <name>: a repository with the choice's scripts and the parts app and docs, whose lists
# are empty.
repo() {
  local dir="$work/$1" part
  mkdir -p "$dir/scripts/checks"
  cp "$here/scripts/changed-parts.sh" "$here/scripts/retry.sh" "$here/scripts/check-path-edges.py" \
    "$dir/scripts/"
  cp "$here/scripts/checks/lib.sh" "$dir/scripts/checks/"
  echo 'all ^scripts/' >"$dir/scripts/checks/shared-paths.txt"
  for part in app docs; do
    mkdir "$dir/scripts/checks/$part"
    echo "A part of a test" >"$dir/scripts/checks/$part/description"
    echo 1 >"$dir/scripts/checks/$part/order"
    echo "Run it." >"$dir/scripts/checks/$part/how-to-run.md"
    echo docs >"$dir/scripts/checks/$part/job"
    : >"$dir/scripts/checks/$part/paths"
  done
  git -C "$dir" init -q
}

# file <repository> <path> <content>
file() {
  mkdir -p "$(dirname "$work/$1/$2")"
  printf '%s\n' "$3" >"$work/$1/$2"
}

# paths <repository> <part> <pattern>...: the part's list.
paths() {
  local dir="$work/$1/scripts/checks/$2"
  shift 2
  printf '%s\n' "$@" >"$dir/paths"
}

# check <case> <repository> <want exit code> <text the output holds, or none>
check() {
  local got status=0
  got="$(cd "$work/$2" && python3 scripts/check-path-edges.py 2>&1)" || status=$?
  if [ "$status" != "$3" ] || { [ -n "$4" ] && [[ "$got" != *"$4"* ]]; }; then
    printf 'FAIL %s: exit %s (want %s, with "%s"), output:\n%s\n' "$1" "$status" "$3" "$4" "$got"
    failures=$((failures + 1))
  fi
}

# lacks <case> <repository> <text the output must not hold>
lacks() {
  local got
  got="$(cd "$work/$2" && python3 scripts/check-path-edges.py 2>&1)" || true
  if [[ "$got" == *"$3"* ]]; then
    printf 'FAIL %s: the output holds "%s":\n%s\n' "$1" "$3" "$got"
    failures=$((failures + 1))
  fi
}

repo empty
check "no edge" empty 0 "the lists hold all 0 edges"

# A Cargo path dependency: the package reads the one it names, and the message says where the
# pattern goes.
repo cargo
file cargo app/Cargo.toml $'[package]\nname = "app"\n[dependencies]\nlib = { path = "../lib" }'
file cargo app/src/lib.rs '//! app'
file cargo lib/Cargo.toml $'[package]\nname = "lib"'
file cargo lib/src/lib.rs '//! lib'
paths cargo app '^app/'
check "a Cargo path dependency" cargo 1 \
  "lib/: the app part reads app/ as a whole, which reads it (app/Cargo.toml:4: a Cargo path dependency), but no pattern of scripts/checks/app/paths matches it; add: ^lib/"
paths cargo app '^app/' '^lib/'
check "a Cargo path dependency with its pattern" cargo 0 ""
# A part that names one file of the package reads only that file.
paths cargo app '^app/Cargo\.toml$'
check "a part that reads one file of a package" cargo 0 ""
# A pattern of the part's reads file covers an edge too, so that CI can leave the file to
# another part while a pass on this machine is still kept only while it is unchanged.
paths cargo app '^app/'
echo '^lib/' >"$work/cargo/scripts/checks/app/reads"
check "a Cargo path dependency in the part's reads file" cargo 0 ""
rm "$work/cargo/scripts/checks/app/reads"

# A dev-dependency is read by the package's tests, which a part may leave out.
repo dev
file dev app/Cargo.toml $'[package]\nname = "app"\n[dev-dependencies]\nlib = { path = "../lib" }'
file dev lib/Cargo.toml $'[package]\nname = "lib"'
file dev app/tests/t.rs '// a test'
paths dev app '^app/'
check "a dev-dependency" dev 1 "lib/: the app part reads app/tests/ as a whole"
paths dev app '!^app/tests/' '^app/'
check "a dev-dependency of tests the part leaves out" dev 0 ""

# CMake: a CMakeLists.txt reads what it adds and what it includes, with a path from its
# directory or from a variable set to one.
repo cmake
file cmake lib/CMakeLists.txt 'project(lib)'
file cmake lib/pin.cmake 'set(PIN 1)'
file cmake app/CMakeLists.txt $'set(root ${CMAKE_CURRENT_LIST_DIR}/..)\nadd_subdirectory(../lib lib EXCLUDE_FROM_ALL)\ninclude(${root}/lib/pin.cmake)'
paths cmake app '^app/CMakeLists\.txt$'
check "add_subdirectory" cmake 1 \
  "lib/CMakeLists.txt: the app part reads app/CMakeLists.txt, which reads it (app/CMakeLists.txt:2: add_subdirectory), but no pattern of scripts/checks/app/paths matches it; add: ^lib/CMakeLists\\.txt\$"
check "include" cmake 1 \
  "lib/pin.cmake: the app part reads app/CMakeLists.txt, which reads it (app/CMakeLists.txt:3: include)"
# The docs part reads the files it names as text, and is held to nothing through them.
paths cmake docs '^app/CMakeLists\.txt$'
lacks "a part that reads files as text" cmake "the docs part"
paths cmake app '^app/CMakeLists\.txt$' '^lib/'
check "CMake with its patterns" cmake 0 ""
# A step under a condition, in a function, or after a return() is not taken by every build.
file cmake app/CMakeLists.txt $'if(X)\n  add_subdirectory(../lib)\nendif()\nfunction(f)\n  include(../lib/pin.cmake)\nendfunction()\nif(Y)\n  return()\nendif()\ninclude(${CMAKE_CURRENT_SOURCE_DIR}/../lib/pin.cmake)'
paths cmake app '^app/CMakeLists\.txt$'
check "CMake under a condition" cmake 0 "the lists hold all 0 edges"

# A folder of agent/ reads the CMakeLists.txt of each folder of agent/ports/ it builds on.
repo builds-on
file builds-on agent/ports/new/CMakeLists.txt 'iof_builds_on(chip shared ${more})'
file builds-on agent/ports/chip/CMakeLists.txt 'project(chip)'
file builds-on agent/ports/shared/CMakeLists.txt 'project(shared)'
paths builds-on app '^agent/ports/(chip|new)/'
check "iof_builds_on" builds-on 1 \
  "agent/ports/shared/CMakeLists.txt: the app part reads agent/ports/new/CMakeLists.txt, which reads it (agent/ports/new/CMakeLists.txt:1: iof_builds_on)"
paths builds-on app '^agent/ports/(chip|new|shared)/'
check "iof_builds_on with its patterns" builds-on 0 "the lists hold all 2 edges"

# A file whose name git would quote is checked as any other.
repo odd
file odd $'app/é\t"\nb/CMakeLists.txt' 'add_subdirectory(../../lib lib)'
file odd lib/CMakeLists.txt 'project(lib)'
file odd $'app/\xe9' 'not valid UTF-8'
paths odd app '^app/'
check "odd file names" odd 1 "lib/CMakeLists.txt: the app part reads app/é"
paths odd app '^app/' '^lib/'
check "odd file names with their patterns" odd 0 "the lists hold all 1 edges"

# Rust: the directory of a source reads what include_str!, include_bytes! and #[path] name.
repo rust
file rust app/Cargo.toml $'[package]\nname = "app"'
file rust app/src/lib.rs 'pub const TEXT: &str = include_str!("../../data/text.txt");'
file rust data/text.txt 'text'
file rust app/tests/shared.rs $'#[path = "../../shared/s.rs"]\nmod s;'
file rust shared/s.rs '// shared'
paths rust app '^app/'
check "include_str!" rust 1 \
  "data/text.txt: the app part reads app/src/ as a whole, which reads it (app/src/lib.rs:1: include_str!), but no pattern of scripts/checks/app/paths matches it; add: ^data/text\\.txt\$"
check "#[path]" rust 1 "shared/s.rs: the app part reads app/tests/ as a whole, which reads it (app/tests/shared.rs:1: #[path])"
paths rust app '!^app/tests/' '^app/' '^data/text\.txt$'
check "Rust with its patterns, and the tests left out" rust 0 ""

# A test opens a file by its path from its package, where cargo runs it, or from
# CARGO_MANIFEST_DIR. A directory it names may be read only in part, so it is no edge.
repo opens
file opens app/Cargo.toml $'[package]\nname = "app"'
file opens app/tests/open.rs $'let a = std::fs::read("../vectors/a.cbor");\nlet b = concat!(env!("CARGO_MANIFEST_DIR"), "/../vectors/b.cbor");\nlet dir = std::path::Path::new("../vectors");'
file opens vectors/a.cbor 'a'
file opens vectors/b.cbor 'b'
paths opens app '^app/'
check "a file a test opens" opens 1 "vectors/a.cbor: the app part reads app/tests/ as a whole, which reads it (app/tests/open.rs:1: a path a test opens from its package)"
check "a file a test opens from CARGO_MANIFEST_DIR" opens 1 "vectors/b.cbor: the app part reads app/tests/ as a whole"
lacks "a directory a test names" opens "vectors/: "
paths opens app '^app/' '^vectors/(a|b)\.cbor$'
check "the files a test opens, with their patterns" opens 0 ""

# A Dockerfile reads what it copies from its context in the stages every target builds; a
# stage only one target builds is no edge.
repo docker
file docker Dockerfile $'FROM base AS build\nCOPY src/ \\\n  /src/\nFROM build AS one\nCOPY extra.txt /\nFROM scratch AS two\nCOPY --from=build /out /'
file docker src/main.c 'int main(void) { return 0; }'
file docker extra.txt 'extra'
paths docker app '^Dockerfile$'
check "COPY" docker 1 \
  "src/: the app part reads Dockerfile, which reads it (Dockerfile:2: COPY in a stage every target of Dockerfile builds), but no pattern of scripts/checks/app/paths matches it; add: ^src/"
lacks "COPY in a stage one target builds" docker "extra.txt"
paths docker app '^Dockerfile$' '^src/'
check "COPY with its pattern" docker 0 ""

# A file of a sample: its pattern belongs in the sample's check-paths.
repo sample
file sample samples/os/app/check-paths 'app ^CMakeLists\.txt$'
file sample samples/os/app/CMakeLists.txt 'include(${CMAKE_CURRENT_LIST_DIR}/pin.cmake)'
file sample samples/os/app/pin.cmake 'set(PIN 1)'
check "a sample's file" sample 1 "but no pattern of samples/os/app/check-paths matches it; add: app ^pin\\.cmake\$"
file sample samples/os/app/check-paths $'app ^CMakeLists\\.txt$\napp ^pin\\.cmake$'
check "a sample's file with its pattern" sample 0 ""
# A sample's ! pattern leaves its files out of the part.
file sample samples/os/app/check-paths $'app !^CMakeLists\\.txt$\napp .'
check "a sample's file the part leaves out" sample 0 "the lists hold all 1 edges"

# A pattern that matches no file, such as one a removed file left behind, in a part's list, a
# ! pattern included, in a sample's check-paths, which reaches only the sample's files, and
# in shared-paths.txt.
repo dead
file dead app/a.c 'a'
paths dead app '!^app/test/' '^app/' '^gone/'
check "a part's pattern with no file" dead 1 "scripts/checks/app/paths:3: no file matches ^gone/; remove the line or correct it"
check "a ! pattern with no file" dead 1 "scripts/checks/app/paths:1: no file matches !^app/test/;"
file dead scripts/checks/app/reads '^gone-too/'
check "a pattern with no file of what else a part reads" dead 1 "scripts/checks/app/reads:1: no file matches ^gone-too/;"
rm "$work/dead/scripts/checks/app/reads"
paths dead app '^app/'
check "patterns that each match a file" dead 0 ""
file dead samples/os/app/check-paths 'app ^app/'
check "a sample's pattern with no file in the sample" dead 1 "samples/os/app/check-paths:1: no file matches ^app/;"
file dead samples/os/app/check-paths 'app ^check-paths$'
file dead scripts/checks/shared-paths.txt $'all ^scripts/\nnone ^LICENSE$'
check "a shared pattern with no file" dead 1 "scripts/checks/shared-paths.txt:2: no file matches ^LICENSE\$;"

# A list that cannot be read fails with 2, saying why.
repo broken
file broken samples/os/app/check-paths 'nopart .'
check "a list that cannot be read" broken 2 "no part 'nopart'"

if [ "$failures" -ne 0 ]; then
  echo "test-check-path-edges: $failures case(s) failed" >&2
  exit 1
fi
echo "check-path-edges: every case passes"
