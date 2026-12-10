#!/usr/bin/env bash
# Tests scripts/check-release-version.py, which checks that every manifest carries the
# version in .release-please-manifest.json and is one release-please bumps. Each case
# writes a small repository and checks the checker passes it, or fails it naming the
# problem. Then the real repository must pass.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The extra-files of a repository with one Cargo workspace and a Maven project.
extra_files='
  { "type": "toml", "path": "app/Cargo.toml", "jsonpath": "$.package.version" },
  { "type": "toml", "path": "app/Cargo.toml", "jsonpath": "$.dependencies['"'lib'"'].version" },
  { "type": "toml", "path": "lib/Cargo.toml", "jsonpath": "$.package.version" },
  { "type": "toml", "path": "Cargo.lock", "jsonpath": "$.package[?(@.name.value == '"'app'"' || @.name.value == '"'lib'"')].version" },
  { "type": "pom", "path": "java/pom.xml" },
  { "type": "generic", "path": "component/idf_component.yml" }'

# repo: writes a repository whose every version is 1.2.0 into $work/repo.
repo() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/app" "$work/repo/lib" "$work/repo/java" "$work/repo/component"
  printf 'version: "1.2.0" # x-release-please-version\ndependencies:\n  idf:\n    version: ">=5.3"\n' \
    >"$work/repo/component/idf_component.yml"
  printf '{ ".": "1.2.0" }\n' >"$work/repo/.release-please-manifest.json"
  printf '{ "release-type": "simple", "packages": { ".": { "extra-files": [%s\n] } } }\n' \
    "$extra_files" >"$work/repo/release-please-config.json"
  printf '[workspace]\nmembers = ["app", "lib"]\n' >"$work/repo/Cargo.toml"
  printf '[package]\nname = "app"\nversion = "1.2.0"\n\n[dependencies]\nlib = { version = "1.2.0", path = "../lib" }\nserde = "1"\n' \
    >"$work/repo/app/Cargo.toml"
  printf '[package]\nname = "lib"\nversion = "1.2.0"\n' >"$work/repo/lib/Cargo.toml"
  printf 'version = 4\n\n[[package]]\nname = "app"\nversion = "1.2.0"\n\n[[package]]\nname = "lib"\nversion = "1.2.0"\n\n[[package]]\nname = "serde"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n' \
    >"$work/repo/Cargo.lock"
  printf '<?xml version="1.0"?>\n<project xmlns="http://maven.apache.org/POM/4.0.0">\n  <artifactId>x</artifactId>\n  <version>1.2.0</version>\n  <dependencies><dependency><version>3.0.0</version></dependency></dependencies>\n</project>\n' \
    >"$work/repo/java/pom.xml"
}

# check <case> <want pass|fail> <text the output must contain, or empty>
check() {
  local name=$1 want=$2 expected=$3 got
  if python3 scripts/check-release-version.py "$work/repo" >"$work/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/out"
    failures=$((failures + 1))
  elif [ -n "$expected" ] && ! grep -qF -- "$expected" "$work/out"; then
    echo "$name: output lacks '$expected'"; cat "$work/out"
    failures=$((failures + 1))
  fi
}

repo
check 'every version agrees' pass 'release version 1.2.0: 5 files agree'

repo
sed -i 's/^version = "1.2.0"/version = "1.1.0"/' "$work/repo/lib/Cargo.toml"
check 'a package version differs' fail 'lib/Cargo.toml: package lib is 1.1.0, not 1.2.0'

repo
sed -i 's/lib = { version = "1.2.0"/lib = { version = "1.1.0"/' "$work/repo/app/Cargo.toml"
check 'a path dependency version differs' fail 'app/Cargo.toml: dependency lib is 1.1.0, not 1.2.0'

repo
sed -i '/name = "lib"/{n;s/1.2.0/1.1.0/}' "$work/repo/Cargo.lock"
check 'a locked package of the repository differs' fail 'Cargo.lock: package lib is 1.1.0, not 1.2.0'

repo
sed -i 's|<version>1.2.0</version>|<version>1.1.0</version>|' "$work/repo/java/pom.xml"
check 'a Maven project version differs' fail 'java/pom.xml: project is 1.1.0, not 1.2.0'

repo
printf '{ ".": "1.3.0" }\n' >"$work/repo/.release-please-manifest.json"
check 'the manifest moved on' fail 'app/Cargo.toml: package app is 1.2.0, not 1.3.0'

repo
mkdir "$work/repo/tool"
printf '[package]\nname = "tool"\nversion = "1.2.0"\n' >"$work/repo/tool/Cargo.toml"
check 'a Cargo.toml release-please does not bump' fail 'tool/Cargo.toml: not in the extra-files'

repo
mkdir "$work/repo/other"
printf '<project><version>1.2.0</version></project>\n' >"$work/repo/other/pom.xml"
check 'a pom.xml release-please does not bump' fail 'other/pom.xml: not in the extra-files'

repo
printf '\n[[package]]\nname = "tool"\nversion = "1.2.0"\n' >>"$work/repo/Cargo.lock"
check 'a locked package the jsonpath does not name' fail "Cargo.lock: package tool is not named in its jsonpath"

repo
sed -i "/dependencies\['lib'\]/d" "$work/repo/release-please-config.json"
check 'a path dependency no jsonpath bumps' fail 'app/Cargo.toml: dependency lib is not named in its jsonpath'

# A jsonpath that bumps the same name in another table does not bump this one.
repo
printf '[dev-dependencies]\nlib = { version = "1.2.0", path = "../lib" }\n' >>"$work/repo/app/Cargo.toml"
check 'a path dev-dependency only a dependencies jsonpath names' fail 'app/Cargo.toml: dev-dependency lib is not named in its jsonpath'

repo
printf '[dev-dependencies]\nlib = { path = "../lib" }\n' >>"$work/repo/lib/Cargo.toml"
check 'a path dependency with no version' pass ''

repo
rm "$work/repo/lib/Cargo.toml"
check 'a listed file is missing' fail 'lib/Cargo.toml: in the extra-files but missing'

repo
sed -i 's/^version: "1.2.0"/version: "1.1.0"/' "$work/repo/component/idf_component.yml"
check 'an ESP-IDF component version differs' fail 'component/idf_component.yml: component is 1.1.0, not 1.2.0'

# release-please finds the version to bump in such a file by this comment alone.
repo
sed -i 's/ # x-release-please-version//' "$work/repo/component/idf_component.yml"
check 'an ESP-IDF component version with no marker' fail 'component/idf_component.yml: its version line lacks # x-release-please-version'

repo
mkdir "$work/repo/other"
printf 'version: 1.2.0\n' >"$work/repo/other/idf_component.yml"
check 'an idf_component.yml release-please does not bump' fail 'other/idf_component.yml: not in the extra-files'

# A firmware's manifest names what it depends on and has no version of its own, and what
# the component manager downloads is another project's.
repo
mkdir -p "$work/repo/firmware/managed_components/x"
printf 'dependencies:\n  idf:\n    version: ">=5.3"\n' >"$work/repo/firmware/idf_component.yml"
printf 'version: 9.0.0\n' >"$work/repo/firmware/managed_components/x/idf_component.yml"
check 'a manifest with no version, and downloaded components' pass '5 files agree'

repo
mkdir -p "$work/repo/research/spikes/s" "$work/repo/app/target/x"
printf '[package]\nname = "s"\nversion = "9.0.0"\n' >"$work/repo/research/spikes/s/Cargo.toml"
printf '[package]\nname = "x"\nversion = "9.0.0"\n' >"$work/repo/app/target/x/Cargo.toml"
check 'spikes and build output are not released' pass ''

python3 scripts/check-release-version.py >"$work/out" 2>&1 || { echo 'the repository:'; cat "$work/out"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures check-release-version case(s) failed"
  exit 1
fi
echo 'check-release-version: all cases pass'
