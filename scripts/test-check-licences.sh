#!/usr/bin/env bash
# Tests the licence check scripts/check.sh runs with server/deny.toml (IOF-55): a crate
# under an allowed licence passes and one under any other licence fails. Each case
# checks a crate made for it, with no dependencies, so it needs no network.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
# Holds every case's directory, so one left by a case that stops the script goes too.
cases="$(mktemp -d)"
trap 'rm -rf "$cases"' EXIT

# check <case> <want pass|fail> <licence, or "" for none> [text the output must contain]
check() {
  local name=$1 want=$2 licence=$3 text=${4:-} work got
  work=$(mktemp -d -p "$cases")
  mkdir "$work/src"
  : >"$work/src/lib.rs"
  printf '[package]\nname = "licence-case"\nversion = "0.1.0"\nedition = "2024"\n' >"$work/Cargo.toml"
  if [ -n "$licence" ]; then printf 'license = "%s"\n' "$licence" >>"$work/Cargo.toml"; fi
  if cargo deny --manifest-path "$work/Cargo.toml" --config server/deny.toml check licenses \
    >"$work/output" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/output"
    failures=$((failures + 1))
  elif [ -n "$text" ] && ! grep -qF "$text" "$work/output"; then
    echo "$name: output lacks \"$text\""; cat "$work/output"
    failures=$((failures + 1))
  fi
  rm -rf "$work"
}

check "Apache-2.0 crate" pass "Apache-2.0"
check "GPL crate" fail "GPL-3.0-only" "error[rejected]"
check "crate with no licence" fail "" "error[unlicensed]"

if [ "$failures" -gt 0 ]; then
  echo "test-check-licences: $failures case(s) failed" >&2
  exit 1
fi
echo "licence check: passes Apache-2.0, refuses others"
