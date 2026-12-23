#!/usr/bin/env bash
# Tests scripts/check-docs.py. Each case writes a small repository with living requirements
# and one living design, then checks the checker passes it, or fails it naming the problem.
# Then the real repository must pass.
set -euo pipefail
# What a case here leaves out, the part does not (pass_not_kept in scripts/checks/lib.sh).
unset IOF_CHECK_NOT_KEPT
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# No case compares with a base commit unless it makes one.
export IOF_DOCS_BASE=

# repo: writes into $work/repo a repository whose requirements define IOF-1 and IOF-2,
# whose design x cites IOF-1, whose README links both, and whose platform table has one row.
repo() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/requirements" "$work/repo/design"
  printf '# Requirements\n\n| ID | Requirement |\n|---|---|\n| IOF-1 | One. |\n| IOF-2 | Two. |\n' \
    >"$work/repo/requirements/iof.md"
  printf '# Design\n\nAnswers IOF-1.\n' >"$work/repo/design/x.md"
  printf '# R\n\n[Requirements](requirements/iof.md) and [design](design/x.md)\n' >"$work/repo/README.md"
  mkdir -p "$work/repo/samples/linux/serial"
  platforms '| Linux | [Samples](samples/linux) |'
}

# platforms <row>...: gives the README a platform table of those rows, then text after it.
platforms() {
  sed -i '/^| Platform /,$d' "$work/repo/README.md"
  printf '%s\n' '| Platform | Start here |' '|---|---|' "$@" '' 'After the table.' \
    >>"$work/repo/README.md"
}

# decision <path under design/x/decisions> <status>: writes a decision about design x.
decision() {
  mkdir -p "$work/repo/design/x/decisions"
  printf '# A decision\n\n| | |\n|---|---|\n| Status | %s |\n| Date | 2026-12-10 |\n\nAnswers IOF-2.\n' "$2" \
    >"$work/repo/design/x/decisions/$1"
}

# commit: makes the repository a git repository with one commit, and compares with it.
commit() {
  git -C "$work/repo" init -q
  git -C "$work/repo" add -A
  git -C "$work/repo" -c user.name=test -c user.email=test@example.com commit -qm base
  IOF_DOCS_BASE=$(git -C "$work/repo" rev-parse HEAD)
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
  IOF_DOCS_BASE=
}

repo
check 'every cited ID is defined' pass 'documents agree: 2 requirements, 3 documents, 0 decisions'

repo
printf '| IOF-2 | Another two. |\n' >>"$work/repo/requirements/iof.md"
check 'an ID two requirements have' fail 'requirements/iof.md: defines IOF-2 2 times'

repo
printf 'Answers IOF-999.\n' >>"$work/repo/design/x.md"
check 'an ID the requirements do not define' fail 'design/x.md: cites IOF-999, which requirements/iof.md does not define'

repo
printf '[Gone](../gone.md)\n' >>"$work/repo/design/x.md"
check 'a link that does not resolve' fail 'design/x.md: link to ../gone.md does not resolve'

# A decision keeps the links it had when it was written: they are checked against the base
# commit only as the decision adds them.
# moved: gives the repository a guide, docs/g.md, and an Accepted decision that links it,
# commits them, then moves the guide.
moved() {
  repo
  mkdir -p "$work/repo/docs"
  printf '# G\n' >"$work/repo/docs/g.md"
  decision 2026-12-10-a-topic.md Accepted
  printf '[Guide](../../../docs/g.md)\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
  commit
  mv "$work/repo/docs/g.md" "$work/repo/docs/guide.md"
}

moved
check 'an unchanged Accepted decision links what has moved' pass 'documents agree'

moved
sed -i 's/^| Status | Accepted |$/| Status | Superseded by [the next](2026-12-11-the-next.md) |/' \
  "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
decision 2026-12-11-the-next.md Accepted
check 'a decision superseded after what it links has moved' pass 'documents agree'

moved
sed -i 's/^| Status | Accepted |$/| Status | Superseded by [the next](2026-12-11-teh-next.md) |/' \
  "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
decision 2026-12-11-the-next.md Accepted
check 'a decision superseded by a successor that is not there' fail 'link to 2026-12-11-teh-next.md does not resolve'

moved
decision 2026-12-11-the-next.md Accepted
printf '[Guide](../../../docs/g.md)\n' >>"$work/repo/design/x/decisions/2026-12-11-the-next.md"
check 'a new decision links what is not there' fail 'design/x/decisions/2026-12-11-the-next.md: link to ../../../docs/g.md does not resolve'

repo
decision 2026-12-10-a-topic.md Proposed
commit
printf '[Gone](../../gone.md)\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'a changed decision adds a link that does not resolve' fail 'link to ../../gone.md does not resolve'

moved
printf '[Guide](g.md)\n' >"$work/repo/docs/other.md"
git -C "$work/repo" add -A
git -C "$work/repo" -c user.name=test -c user.email=test@example.com commit -qm other
IOF_DOCS_BASE=$(git -C "$work/repo" rev-parse HEAD)
check 'an unchanged guide links what has moved' fail 'docs/other.md: link to g.md does not resolve'

repo
decision 2026-12-10-a-topic.md Accepted
printf '[Gone](../../gone.md)\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'no base commit to find the links a decision adds' pass 'the links of decisions are not checked'

repo
decision 2026-12-10-a-topic.md Accepted
printf '[Decision](design/x/decisions/2026-12-10-a-topic.md)\n' >>"$work/repo/README.md"
check 'the README links a decision' fail 'README.md: links design/x/decisions/2026-12-10-a-topic.md, not a living document'

repo
printf '[Designs](design/)\n' >>"$work/repo/README.md"
check 'the README links the design folder' pass 'documents agree'

repo
mkdir -p "$work/repo/design/x"
printf '# Design\n' >"$work/repo/design/x/v2.md"
check 'a copy of a design as a version' fail 'design/x/v2.md: neither a living document'

repo
mkdir -p "$work/repo/design/x"
printf '# Changes\n' >"$work/repo/design/x/changelog.md"
check 'a changelog beside a design' fail 'design/x/changelog.md: neither a living document'

repo
decision 2026-12-10-a-topic.md Proposed
mkdir -p "$work/repo/requirements/iof/decisions"
cp "$work/repo/design/x/decisions/2026-12-10-a-topic.md" "$work/repo/requirements/iof/decisions/2026-12-09-b.md"
check 'decisions about a design and the requirements' pass 'documents agree: 2 requirements, 5 documents, 2 decisions'

repo
decision 2026-12-10-a-topic.md 'Superseded by [the next one](2026-12-11-next.md)'
decision 2026-12-11-next.md Accepted
check 'a decision another supersedes' pass '2 decisions'

repo
decision a-topic.md Accepted
check 'a decision named without a date' fail 'design/x/decisions/a-topic.md: not named by a date and a topic'

repo
decision 2026-13-40-a-topic.md Accepted
check 'a decision named by no real date' fail 'design/x/decisions/2026-13-40-a-topic.md: not named by a date and a topic'

repo
decision 2026-12-10.md Accepted
check 'a decision named by a date and no topic' fail 'design/x/decisions/2026-12-10.md: not named by a date and a topic'

repo
decision 2026-12-10-A_Topic.md Accepted
check 'a decision whose topic is not lowercase words' fail 'design/x/decisions/2026-12-10-A_Topic.md: not named by a date and a topic'

repo
decision 2026-12-10-a-topic.md Accepted
sed -i '/^| Status /d' "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'a decision with no Status' fail 'design/x/decisions/2026-12-10-a-topic.md: needs one Status row'

repo
decision 2026-12-10-a-topic.md Approved
check 'a decision with a Status of no known kind' fail 'design/x/decisions/2026-12-10-a-topic.md: needs one Status row'

repo
decision 2026-12-10-a-topic.md Accepted
commit
printf 'More.\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'an Accepted decision edited' fail 'design/x/decisions/2026-12-10-a-topic.md: an Accepted decision is edited beyond its Status'

# One whose name git would quote, and one with a space.
repo
decision 2026-12-10-é.md Accepted
commit
rm "$work/repo/design/x/decisions/2026-12-10-é.md"
check 'an Accepted decision with an odd name removed' fail 'design/x/decisions/2026-12-10-é.md: an Accepted decision is removed'

repo
decision '2026-12-10-a topic.md' Accepted
commit
rm "$work/repo/design/x/decisions/2026-12-10-a topic.md"
check 'an Accepted decision with a space in its name removed' fail 'design/x/decisions/2026-12-10-a topic.md: an Accepted decision is removed'

repo
decision 2026-12-10-a-topic.md Accepted
commit
sed -i 's/^| Status | Accepted |$/| Status | Superseded by [the next one](2026-12-11-next.md) |/' \
  "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
decision 2026-12-11-next.md Accepted
check 'an Accepted decision whose Status alone changes' pass '2 decisions'

repo
decision 2026-12-10-a-topic.md Accepted
commit
rm "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'an Accepted decision removed' fail 'design/x/decisions/2026-12-10-a-topic.md: an Accepted decision is removed'

repo
decision 2026-12-10-a-topic.md Proposed
commit
printf 'More.\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
sed -i 's/^| Status | Proposed |$/| Status | Accepted |/' "$work/repo/design/x/decisions/2026-12-10-a-topic.md"
check 'a Proposed decision edited and accepted' pass '1 decisions'

repo
check 'no base commit' pass 'edits to Accepted decisions and the links of decisions are not checked'

# In a pull request's CI the base is the main the checkout was merged into, which a clone one
# commit deep fetches, not main as it is by then: a decision main has gained since is no
# decision removed, and one the pull request edits is still found.
# pull_request <edit>: the checkout, after the pull request ran that command.
pull_request() {
  local origin="$work/origin"
  repo
  decision 2026-12-10-a-topic.md Accepted
  commit
  rm -rf "$origin"
  mv "$work/repo" "$origin"
  git -C "$origin" config user.name test
  git -C "$origin" config user.email test@example.com
  git -C "$origin" config uploadpack.allowAnySHA1InWant true
  git -C "$origin" branch -M main
  git -C "$origin" checkout -q -b change
  (cd "$origin" && eval "$1")
  git -C "$origin" commit -qam change
  git -C "$origin" checkout -q -b merge main
  git -C "$origin" merge -q --no-ff -m merge change
  git -C "$origin" checkout -q main
  cp "$origin/design/x/decisions/2026-12-10-a-topic.md" "$origin/design/x/decisions/2026-12-11-later.md"
  git -C "$origin" add -A
  git -C "$origin" commit -qm later
  git clone -q --depth=1 --branch merge "file://$origin" "$work/repo"
  # Git keeps no empty directory, which the sample is.
  mkdir -p "$work/repo/samples/linux/serial"
  unset IOF_DOCS_BASE
}
pull_request 'echo >>design/x.md'
GITHUB_BASE_REF=main check 'a decision main gained since the merge' pass ' 1 decisions'
pull_request 'echo More. >>design/x/decisions/2026-12-10-a-topic.md'
GITHUB_BASE_REF=main check "a decision the pull request edits" fail 'an Accepted decision is edited beyond its Status'
pull_request 'echo >>design/x.md'
git -C "$work/repo" fetch -q --depth=1 origin change
git -C "$work/repo" checkout -q FETCH_HEAD
GITHUB_BASE_REF=main check 'a checkout that is no merge' fail "HEAD is not the pull request's merge"
export IOF_DOCS_BASE=

# push_to_main <edit>: a checkout of main, one commit deep, after a commit that ran that
# command landed on it, as on a push to main.
push_to_main() {
  local origin="$work/origin"
  repo
  printf '# Guide\n' >"$work/repo/docs-g.md"
  decision 2026-12-10-a-topic.md Accepted
  printf '[Guide](../../../docs-g.md)\n' >>"$work/repo/design/x/decisions/2026-12-10-a-topic.md"
  commit
  rm -rf "$origin"
  mv "$work/repo" "$origin"
  git -C "$origin" config user.name test
  git -C "$origin" config user.email test@example.com
  git -C "$origin" config uploadpack.allowAnySHA1InWant true
  git -C "$origin" branch -M main
  (cd "$origin" && eval "$1")
  git -C "$origin" add -A
  git -C "$origin" commit -qm landed
  git clone -q --depth=1 --branch main "file://$origin" "$work/repo"
  mkdir -p "$work/repo/samples/linux/serial"
  unset IOF_DOCS_BASE
}
push_to_main 'git mv docs-g.md docs-guide.md'
GITHUB_BASE_REF= check 'on main, a decision unchanged by the commit links a guide it moved' pass 'compared with the commit before it'
push_to_main 'printf "# New\n\n| | |\n|---|---|\n| Status | Accepted |\n\nAnswers IOF-2. [Gone](../../../gone.md)\n" >design/x/decisions/2026-12-11-new.md'
GITHUB_BASE_REF= check 'on main, the commit that brings in a decision with a broken link' fail 'link to ../../../gone.md does not resolve'
repo
decision 2026-12-10-a-topic.md Accepted
unset IOF_DOCS_BASE
CI=true GITHUB_BASE_REF= check 'in CI, no base commit' fail 'CI checks every part rather than skip one'
export IOF_DOCS_BASE=

repo
platforms '| Linux | [Samples](samples/linux) |' '| Zephyr | [Guide](requirements/iof.md) |'
check 'a platform with no samples' fail 'README.md: the platform table row Zephyr links no folder of samples'

repo
platforms '| Linux | [Sample](samples/linux/serial) |'
check 'a link to one sample, not to the folder of samples' fail 'README.md: the platform table row Linux links no folder of samples'

repo
mkdir -p "$work/repo/samples/zephyr"
platforms '| Zephyr | [Samples](samples/zephyr) |'
check 'a folder of samples with no sample in it' fail 'README.md: the platform table row Zephyr links no folder of samples'

repo
platforms '| Linux | [Guide](requirements/iof.md) and [samples](samples/linux/) |'
check 'a folder of samples, beside a guide' pass 'documents agree'

repo
printf 'x\n' >"$work/repo/samples/linux/serial/CMakeLists.txt"
check 'a sample with no README' fail 'samples/linux/serial: a sample with no README.md'

repo
mkdir -p "$work/repo/samples/quickstart" "$work/repo/samples/linux/serial/src"
printf 'x\n' >"$work/repo/samples/linux/serial/README.md"
printf 'x\n' >"$work/repo/samples/linux/serial/src/main.c"
printf 'x\n' >"$work/repo/samples/quickstart/start.sh"
check 'a sample directly under samples/ with no README' fail 'samples/quickstart: a sample with no README.md'

repo
mkdir -p "$work/repo/samples/linux/serial/src"
printf 'x\n' >"$work/repo/samples/linux/serial/README.md"
printf 'x\n' >"$work/repo/samples/linux/serial/src/main.c"
check 'a folder inside a sample is not a sample' pass 'documents agree'

repo
platforms
check 'a platform table with no rows' fail 'README.md: no platform table'

repo
printf '# R\n\n[Requirements](requirements/iof.md)\n' >"$work/repo/README.md"
check 'no platform table' fail 'README.md: no platform table'

# api: gives the repository an operator API with two routes and a webhook event list, and
# designs whose tables hold them all.
api() {
  mkdir -p "$work/repo/server/iof-server/src"
  printf '{"paths": {"/v1/flags": {}, "/v1/flags/{name}": {}}}\n' \
    >"$work/repo/server/iof-server/openapi.json"
  printf 'pub const EVENT_TYPES: [&str; 2] = [\n    "flag.created",\n    "plugin",\n];\n' \
    >"$work/repo/server/iof-server/src/webhooks.rs"
  printf '# S\n\n| `GET /v1/flags` |\n' >"$work/repo/design/server.md"
  printf '# R\n\n| `DELETE /v1/flags/{name}` |\n' >"$work/repo/design/roles.md"
  printf '# W\n\n| `flag.created` | x |\n| `plugin.<name>` | x |\n' >"$work/repo/design/webhooks.md"
}

repo
api
check 'every route and event in a design table' pass 'documents agree'

repo
api
# A longer route and a mention outside a table are not the route.
printf '# S\n\n`GET /v1/flags`\n\n| `GET /v1/flags/{name}/state` |\n' >"$work/repo/design/server.md"
check 'a route in no design table' fail 'no table of design/server.md or design/roles.md has the route /v1/flags'

repo
api
sed -i '/flag.created/d' "$work/repo/design/webhooks.md"
check 'a webhook event with no row' fail 'design/webhooks.md: no row for the event flag.created'

repo
api
printf '// moved\n' >"$work/repo/server/iof-server/src/webhooks.rs"
check 'no event list to compare' fail 'no EVENT_TYPES to compare design/webhooks.md with'

# configuration <key>...: gives the repository a server configuration of those keys.
configuration() {
  mkdir -p "$work/repo/server/iof-server" "$work/repo/design/server/decisions"
  printf '%s\n' "$@" >"$work/repo/server/iof-server/config-keys.txt"
  printf '# S\n\n## Configuration\n\n| Key | |\n|---|---|\n| `listen`, `database` | x |\n\n## Next\n\n| `later` | x |\n' \
    >"$work/repo/design/server.md"
}

# added <status> <key>: gives the repository a decision of that status that adds the key.
added() {
  printf '# D\n\n| Status | %s |\n|---|---|\n\n### Configuration\n\n| `%s` | x |\n' "$1" "$2" \
    >"$work/repo/design/server/decisions/2026-01-01-d.md"
}

repo
configuration database listen
check 'every configuration key in the design' pass 'documents agree'

repo
configuration database later listen
check 'a configuration key outside the table' fail 'has the key later'

repo
configuration later listen
added Proposed later
check 'a key a proposed decision adds' pass 'documents agree'

repo
configuration later listen
added Rejected later
check 'a key only a rejected decision adds' fail 'has the key later'

repo
configuration listen
printf '# S\n' >"$work/repo/design/server.md"
check 'no configuration table' fail 'no table under a Configuration heading'

# guarantees <row>...: gives the repository docs/poor-links.md with a table of those rows,
# and a test file with the one test `a_test` and a helper.
guarantees() {
  mkdir -p "$work/repo/docs" "$work/repo/tests/poor-link/device/tests"
  printf '#[test]\nfn a_test() {}\nfn helper() {}\n' >"$work/repo/tests/poor-link/device/tests/link.rs"
  printf '%s\n' '# Poor links' '' '| Guarantee | Shown by |' '|---|---|' "$@" >"$work/repo/docs/poor-links.md"
}

repo
guarantees '| Holds. | `a_test` |'
check 'a guarantee with its test' pass 'documents agree'

repo
guarantees '| Holds. | `a_test` |' '| Lasts. | the tests |'
check 'a guarantee with no test' fail 'docs/poor-links.md: the guarantee "Lasts." names no test'

repo
guarantees '| Holds. | `a_test`, `gone` |'
check 'a guarantee whose test is gone' fail 'docs/poor-links.md: the guarantee "Holds." names `gone`, which is no test in'

repo
guarantees '| Holds. | `helper` |'
check 'a guarantee shown by a helper' fail 'names `helper`, which is no test in'

repo
guarantees
check 'a guarantee table with no rows' fail 'docs/poor-links.md: no guarantee table'

unset IOF_DOCS_BASE
python3 scripts/check-docs.py >"$work/out" 2>&1 || { echo 'the repository:'; cat "$work/out"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures check-docs case(s) failed"
  exit 1
fi
echo 'check-docs: all cases pass'
