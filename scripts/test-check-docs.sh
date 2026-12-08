#!/usr/bin/env bash
# Tests scripts/check-docs.py. Each case writes a small repository with requirements v1
# and v2, then checks the checker passes it, or fails it naming the problem. Then the real
# repository must pass.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# repo: writes into $work/repo a repository whose v1 defines IOF-1 and whose approved v2,
# which the README links, defines IOF-2.
repo() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/requirements/iof" "$work/repo/design/x"
  printf '| Status | Superseded |\n\n| ID | Requirement |\n|---|---|\n| IOF-1 | One. |\n' \
    >"$work/repo/requirements/iof/v1.md"
  printf '| Status | Approved |\n\n| ID | Requirement |\n|---|---|\n| IOF-1 | One. |\n| IOF-2 | Two. |\n' \
    >"$work/repo/requirements/iof/v2.md"
  printf '# Design\n\nAnswers IOF-1.\n' >"$work/repo/design/x/v1.md"
  printf '# R\n\n[Requirements](requirements/iof/v2.md)\n' >"$work/repo/README.md"
}

# check <case> <want pass|fail> <text the output must contain>
check() {
  local name=$1 want=$2 expected=$3 got
  if python3 scripts/check-docs.py "$work/repo" >"$work/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/out"
    failures=$((failures + 1))
  elif ! grep -qF -- "$expected" "$work/out"; then
    echo "$name: output lacks '$expected'"; cat "$work/out"
    failures=$((failures + 1))
  fi
}

repo
check 'every cited ID is defined' pass 'documents agree: 2 requirements, 4 documents'

repo
printf 'Answers IOF-2.\n' >>"$work/repo/design/x/v1.md"
check 'an ID only v2 defines' pass 'documents agree: 2 requirements, 4 documents'

repo
printf 'Answers IOF-999.\n' >>"$work/repo/design/x/v1.md"
check 'an ID no version defines' fail 'design/x/v1.md: cites IOF-999, which no requirements version defines'

repo
printf '[Gone](../gone.md)\n' >>"$work/repo/design/x/v1.md"
check 'a link that does not resolve' fail 'design/x/v1.md: link to ../gone.md does not resolve'

repo
printf '[Old](requirements/iof/v1.md)\n' >>"$work/repo/README.md"
check 'the README links a version not approved' fail 'README.md: links requirements/iof/v1.md, whose Status is not Approved'

repo
printf '| Status | Approved |\n' >>"$work/repo/design/x/v1.md"
printf '| Status | Approved |\n' >"$work/repo/design/x/v2.md"
check 'a design with two approved versions' fail 'design/x: more than one version is Approved: v1.md, v2.md'

repo
mkdir -p "$work/repo/design/rust"
printf '| Status | Approved |\n' >"$work/repo/design/rust/v1.md"
printf '| Status | Approved |\n' >"$work/repo/design/rust/v1.1.md"
check 'an approved version that only adds to another' pass 'documents agree: 2 requirements, 6 documents'

python3 scripts/check-docs.py >"$work/out" 2>&1 || { echo 'the repository:'; cat "$work/out"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures check-docs case(s) failed"
  exit 1
fi
echo 'check-docs: all cases pass'
