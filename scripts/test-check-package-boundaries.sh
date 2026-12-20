#!/usr/bin/env bash
# Tests scripts/check-package-boundaries.py on repositories made for each case: tests that
# another package reads, and CARGO_MANIFEST_DIR in a library, in test code and in comments.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# repo: a repository of two Cargo packages, a and b, that breaks neither rule.
repo() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/a/src" "$work/repo/a/tests/common" "$work/repo/b/src"
  printf '[package]\nname = "a"\n' >"$work/repo/a/Cargo.toml"
  printf '[package]\nname = "b"\n' >"$work/repo/b/Cargo.toml"
  printf 'pub fn a() {}\n' >"$work/repo/a/src/lib.rs"
  printf 'pub fn b() {}\n' >"$work/repo/b/src/lib.rs"
  printf 'pub fn shared() {}\n' >"$work/repo/a/tests/common/mod.rs"
  printf '#[path = "common/mod.rs"]\nmod common;\n' >"$work/repo/a/tests/one.rs"
}

# write <path> <text>: writes a file of the repository.
write() { mkdir -p "$(dirname "$work/repo/$1")"; printf '%s\n' "$2" >"$work/repo/$1"; }

# check <case> <want pass|fail> <text the output must contain>
check() {
  local name=$1 want=$2 expected=$3 got
  git -C "$work/repo" init -q 2>/dev/null || true
  if python3 scripts/check-package-boundaries.py "$work/repo" >"$work/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/out"
    failures=$((failures + 1))
  elif ! grep -qF -- "$expected" "$work/out"; then
    echo "$name: output lacks '$expected'"; cat "$work/out"
    failures=$((failures + 1))
  fi
}

repo
check 'tests that read their own support' pass 'tests stay in their package'

repo
write b/src/lib.rs '#[path = "../../a/tests/common/mod.rs"]
mod common;'
check "a package that reads another's tests" fail 'b/src/lib.rs:1: reads a/tests/common/mod.rs, a test file of a'

repo
write b/tests/two.rs '#[path = "../../a/tests/common/mod.rs"]
mod common;'
check "tests that read another package's tests" fail 'reads a/tests/common/mod.rs, a test file of a'

repo
write tests/suite/src/lib.rs 'pub fn s() {}'
write tests/suite/Cargo.toml '[package]
name = "suite"'
write tests/other/src/lib.rs 'const S: &str = include_str!("../../suite/src/lib.rs");'
write tests/other/Cargo.toml '[package]
name = "other"'
check 'a package of the top-level tests/ that reads another' fail 'a test file of tests/suite'

repo
write a/src/lib.rs 'pub fn data() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }'
check 'a library that names its path' fail 'a/src/lib.rs:1: names CARGO_MANIFEST_DIR outside test code'

repo
write a/src/lib.rs 'pub fn a() {}
#[cfg(test)]
mod tests {
    fn dir() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }
}'
check 'a test module that names its path' pass 'no library names its path'

repo
write a/src/lib.rs '#[cfg(test)]
mod tests {
    fn dir() {}
}
pub fn data() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }'
check 'library code after a test module' fail 'a/src/lib.rs:5: names CARGO_MANIFEST_DIR'

repo
write a/src/lib.rs 'pub mod convert;'
write a/src/convert.rs '#[cfg(test)]
pub mod testing;'
write a/src/convert/testing.rs 'pub fn dir() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }'
check 'a test module in a file of its own' pass 'no library names its path'

repo
write a/src/lib.rs 'pub mod convert;'
write a/src/convert.rs 'pub mod samples;'
write a/src/convert/samples.rs 'pub fn dir() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }'
check 'a library module in a file of its own' fail 'a/src/convert/samples.rs:1: names CARGO_MANIFEST_DIR'

repo
write a/src/lib.rs '// Never env!("CARGO_MANIFEST_DIR") here.
/* nor CARGO_MANIFEST_DIR */
pub fn a() {}'
write a/build.rs 'fn main() { let _ = env!("CARGO_MANIFEST_DIR"); }'
write a/tests/path.rs 'fn dir() -> &'"'"'static str { env!("CARGO_MANIFEST_DIR") }'
write a/examples/path.rs 'fn main() { let _ = env!("CARGO_MANIFEST_DIR"); }'
check 'comments, a build script, a test and an example' pass 'no library names its path'

if [ "$failures" -gt 0 ]; then
  echo "test-check-package-boundaries: $failures case(s) failed" >&2
  exit 1
fi
echo "check-package-boundaries: all cases pass"
