#!/usr/bin/env bash
# Tests scripts/check-ci-installs.py on a repository made for each case: an apt command
# anywhere but scripts/apt-install.sh fails it, and so does a workflow step that installs
# with no timeout of its own below its job's, or that saves a cache on a change request.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/check-ci-installs.py"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

# workflow <job timeout line> <step lines>
workflow() {
  printf 'name: W\non: push\njobs:\n  one:\n    runs-on: ubuntu-24.04\n%s\n    steps:\n      - uses: a/b@c\n%s\n' "$1" "$2"
}
# check <case> <exit code> <text said> <file> <content>
check() {
  local repo="$work/$1" code=0 out
  git init -q "$repo"
  mkdir -p "$repo/$(dirname "$4")"
  printf '%s\n' "$5" >"$repo/$4"
  out="$(python3 "$script" "$repo" 2>&1)" || code=$?
  if [ "$code" != "$2" ] || ! grep -qF -- "$3" <<<"$out"; then
    echo "test-check-ci-installs: $1: want exit $2 saying '$3', got $code:" >&2
    echo "$out" >&2
    status=1
  fi
}

check workflow-apt-get 1 '.github/workflows/w.yml:9:' .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '        run: sudo apt-get update')"
check options-copied 1 'scripts/a.sh:1:' scripts/a.sh 'apt-get -o Acquire::Retries=3 install -y x'
check dockerfile 1 'Dockerfile:2:' Dockerfile $'FROM x\nRUN apt-get update'
check apt 1 'samples/a/b/run.sh:1:' samples/a/b/run.sh 'sudo apt install -y x'
check part-run 1 'scripts/checks/a/run:1:' scripts/checks/a/run 'aptitude install x'
check comment 0 'every' scripts/a.sh '# apt-get is run by scripts/apt-install.sh'
check the-script 0 'every' scripts/apt-install.sh 'apt-get update'
check document 0 'every' docs/a.md 'sudo apt install openocd'
check apt-lists 0 'every' Dockerfile 'RUN apt-install.sh x && rm -rf /var/lib/apt/lists/*'

step='        timeout-minutes: 12
        run: scripts/apt-install.sh x'
check bounded 0 'every' .github/workflows/w.yml "$(workflow '    timeout-minutes: 20' "      - name: I
$step")"
check unbounded 1 "step 'I' installs with no timeout-minutes" .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '      - name: I
        run: scripts/apt-install.sh x')"
check toolchain-unbounded 1 'no timeout-minutes' .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '      - name: T
        run: |
          scripts/fetch-arm-toolchain.sh a b')"
check not-below-job 1 "step 'I' has 12 minutes, not fewer than its job's 12" .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 12' "      - name: I
$step")"
check job-unbounded 1 'its job has no timeout-minutes' .github/workflows/w.yml \
  "$(workflow '    name: One' "      - name: I
$step")"
# A cache keyed on an installer's contents installs nothing.
check cache-key 0 'every' .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' "      - uses: actions/cache@c
        with:
          key: arm-gnu-toolchain-\${{ hashFiles('scripts/fetch-arm-toolchain.sh') }}")"
# A step's limit is its own, not the next step's.
check next-steps-limit 1 "step 'I'" .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '      - name: I
        run: scripts/apt-install.sh x
      - name: J
        timeout-minutes: 1
        run: true')"

# save <condition line>: a step that saves a cache, with that condition.
save() { workflow '    timeout-minutes: 20' "      - name: S
$1        uses: actions/cache/save@c
        with:
          path: a"; }
check save-on-push 0 'every' .github/workflows/w.yml \
  "$(save "        if: github.event_name == 'push' && steps.a.outputs.cache-hit != 'true'"$'\n')"
check save-always 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml "$(save '')"
check save-on-miss 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml \
  "$(save "        if: steps.a.outputs.cache-hit != 'true'"$'\n')"
check save-on-push-or-else 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml \
  "$(save "        if: github.event_name == 'push' && a || b"$'\n')"
# The records of the checks' passes are the one cache a change request saves, by key and path.
passes() { workflow '    timeout-minutes: 20' "      - name: S
        uses: actions/cache/save@c
        with:
          path: $1
          key: $2"; }
check save-passes 0 'every' .github/workflows/w.yml \
  "$(passes build/check-passes/kept/passes.tsv 'check-passes-${{ github.run_id }}')"
check save-passes-of-more 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml \
  "$(passes build/check-passes 'check-passes-1')"
check save-passes-paths 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml \
  "$(passes '|
            build/check-passes/kept/passes.tsv
            target' 'check-passes-1')"
check save-as-passes 1 "step 'S' saves a cache on more than a push" .github/workflows/w.yml \
  "$(passes build/check-passes/kept/passes.tsv 'target-1')"
# An action's steps save too. The real one fails once its guards are gone.
action=.github/actions/rust-cache/save/action.yml
check action-on-push 0 'every' "$action" "$(cat "$action")"
check action-always 1 "step 'Save the build' saves a cache on more than a push" "$action" \
  "$(sed "/if: github.event_name == 'push'/d" "$action")"
# actions/cache saves on every event, so only a small tool may use it.
check cache-tool 0 'every' .github/workflows/w.yml "$(workflow '    timeout-minutes: 20' '      - name: C
        uses: actions/cache@c
        with:
          key: cddl-1')"
check cache-build 1 "step 'C' uses actions/cache, which saves" .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '      - name: C
        uses: actions/cache@c
        with:
          key: maven-1')"
check cache-first 1 "uses actions/cache, which saves" .github/workflows/w.yml \
  "$(workflow '    timeout-minutes: 20' '      - uses: actions/cache@c
        with:
          key: maven-1')"

[ "$status" != 0 ] || echo "check-ci-installs: every case passes"
exit "$status"
