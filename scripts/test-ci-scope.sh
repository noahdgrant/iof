#!/usr/bin/env bash
# Tests scripts/ci-scope.sh: which jobs a draft, a pull request that is ready and a push run.
set -euo pipefail
here="$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
commit() { git add -A && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m "$1"; }
commit base
base="$(git rev-parse HEAD)"
failures=0
# check <case> <want> <files changed> [<variable>=<value>...]
check() {
  local name=$1 want=$2 files=$3 file got
  shift 3
  git reset -q --hard "$base"
  for file in $files; do mkdir -p "$(dirname "$file")" && echo x >"$file"; done
  commit change
  got="$(env EVENT=pull_request DRAFT=false FORK=false HEAD_REF=topic "$@" "$here/scripts/ci-scope.sh")"
  [ "$got" = "$want" ] || { echo "FAIL $name: $got, not $want"; failures=$((failures + 1)); }
}
check "a draft" quick server/a.rs DRAFT=true
check "a draft of documents" quick docs/a.md DRAFT=true
check "ready" full server/a.rs
check "ready, documents alone" documents "docs/a/b.md design/a.md requirements/a.md README.md"
check "documents and code" full "docs/a.md agent/core/a.c"
check "Markdown in the code" full samples/linux/README.md
check "nothing changed" full ""
check "a release" quick "CHANGELOG.md server/Cargo.toml" HEAD_REF=release-please--branches--main
check "a fork's branch of that name" full server/a.rs HEAD_REF=release-please--branches--main FORK=true
check "a push of documents" full docs/a.md EVENT=push DRAFT= FORK= HEAD_REF=
git checkout -q --orphan alone && commit alone
got="$(EVENT=pull_request DRAFT=false FORK=false HEAD_REF=topic "$here/scripts/ci-scope.sh" 2>/dev/null)"
[ "$got" = full ] || { echo "FAIL no parent to compare with: $got, not full"; failures=$((failures + 1)); }
[ "$failures" = 0 ] || exit 1
echo "ci-scope: every case passes"
