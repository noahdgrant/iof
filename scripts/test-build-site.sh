#!/usr/bin/env bash
# Tests scripts/build-site.sh on a small repository made for each case, with the real
# templates: the home page follows the README, the guides are docs/*.md, a draft post is
# nowhere in the built site, nothing is loaded from another site, and a broken internal
# link fails the build. It also builds this repository, to show that no post it marks as a
# draft is published, and that each one builds, links and all, with --drafts. It needs the
# pinned tools that script downloads.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
here="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
base=https://noahdgrant.github.io/iof
repo=https://github.com/noahdgrant/iof

fail() {
  echo "FAIL $*" >&2
  failures=$((failures + 1))
}

# fixture <name>: a repository in $work/<name>, which $r then names.
fixture() {
  r="$work/$1"
  mkdir -p "$r/docs" "$r/agent" "$r/design/thing/decisions" "$r/site/blog"
  cp -r "$here/site/config.toml" "$here/site/templates" "$here/site/static" "$r/site/"
  cp -r "$here/docs/assets" "$r/docs/"
  cat >"$r/README.md" <<'MD'
<h1 align="center">
  <img alt="IoF" src="docs/assets/logo-light.svg">
</h1>

IoF is the fixture's introduction.

## Try it

The [quickstart](docs/quickstart.md) is here.

[![A recording](docs/assets/quickstart.gif)](docs/quickstart.md)

## How the parts fit together

```mermaid
flowchart LR
    O[Operator] --> S[Server]
```

## Where to start

**Operator:** the [install guide](docs/install.md). **Firmware developer:** [Zephyr](docs/install.md#2-make-a-key).

## Licence

Left off the home page.
MD
  cat >"$r/docs/quickstart.md" <<'MD'
# Quickstart

See [the install guide](install.md#2-make-a-key), [the header](../agent/iof.h), [the folder](../agent)
and [below](#next). Markdown writes a link as `[text](nowhere.md)`. A workflow writes `${{ secrets.X }}` and {% raw %} is text.

```sh
echo "[not a link](nowhere.md) {{ and }} {# this #}"
```

## Next
MD
  printf '# Install IoF\n\n## 2. Make a key\n\nWords.\n' >"$r/docs/install.md"
  echo '# Coding standards' >"$r/docs/CODING_STANDARDS.md"
  echo '#pragma once' >"$r/agent/iof.h"
  echo '# Thing' >"$r/design/thing.md"
  printf '# Done\n\n| Status | Accepted |\n' >"$r/design/thing/decisions/2026-01-01-done.md"
  printf '# Open\n\n| Status | Proposed |\n' >"$r/design/thing/decisions/2026-01-02-open.md"
  cat >"$r/site/blog/published.md" <<'MD'
+++
title = "A published post"
date = 2026-01-02
description = "Out in the world."
+++

Read the [quickstart](../../docs/quickstart.md), the [design](../../design/thing.md)
and a [decision](../../design/thing/decisions/2026-01-01-done.md).
MD
  cat >"$r/site/blog/unfinished.md" <<'MD'
+++
title = "Zebra title"
date = 2026-01-03
draft = true
+++

The zebra body, with [a picture](../../docs/zebra.png).
MD
  echo zebra-picture >"$r/docs/zebra.png"
  # A draft may link another draft.
  cat >"$r/site/blog/unfinished-sequel.md" <<'MD'
+++
title = "Zebra sequel"
date = 2026-01-04
draft = true
+++

After [the first part](unfinished.md).
MD
}

build() { "$here/scripts/build-site.sh" --root "$r" --out "$r/out" "$@"; }

# has <file under the output> <text>
has() { grep -qF -- "$2" "$r/out/$1" 2>/dev/null || fail "$1 lacks: $2"; }
lacks() { ! grep -qF -- "$2" "$r/out/$1" 2>/dev/null || fail "$1 has: $2"; }

fixture good
build >"$work/log" 2>&1 || { cat "$work/log" >&2; fail "the fixture does not build"; }
has index.html "introduction."
has index.html "href=\"$base/guides/quickstart/\""
has index.html "href=\"$base/guides/install/#2-make-a-key\""
has index.html "src=\"$base/files/docs/assets/quickstart.gif\""
has index.html "src=\"$base/mermaid.min.js\""
lacks index.html "Left off the home page."
# Mermaid is served with its licence.
has mermaid.LICENSE.txt "MIT License"
has guides/index.html "href=\"$base/guides/install/\""
has guides/index.html "Quickstart"
has guides/quickstart/index.html "href=\"$base/guides/install/#2-make-a-key\""
has guides/quickstart/index.html "href=\"$repo/blob/main/agent/iof.h\""
has guides/quickstart/index.html "href=\"$repo/tree/main/agent\""
has guides/quickstart/index.html '${{ secrets.X }}'
has guides/quickstart/index.html '<code>[text](nowhere.md)</code>'
has guides/quickstart/index.html '[not a link](nowhere.md) {{ and }} {# this #}'
lacks guides/install/index.html mermaid.min.js
# The coding standards are no guide.
lacks guides/index.html "Coding standards"
[ ! -e "$r/out/guides/coding-standards" ] || fail "the coding standards have a page"
has blog/index.html "A published post"
has blog/published/index.html "href=\"$base/guides/quickstart/\""
has blog/published/index.html "href=\"$repo/blob/main/design/thing.md\""
# The draft is nowhere: no page, no title, no body and not the picture only it shows.
[ ! -e "$r/out/blog/unfinished" ] || fail "the draft has a page"
[ ! -e "$r/out/files/docs/zebra.png" ] || fail "the draft's picture is published"
found="$(grep -rilE 'zebra|unfinished' "$r/out" --exclude=mermaid.min.js || true)"
[ -z "$found" ] || fail "the draft shows in: $found"

# A person can still read a draft before it goes out.
build --drafts >"$work/log" 2>&1 || { cat "$work/log" >&2; fail "--drafts does not build"; }
has blog/unfinished/index.html "The zebra body"
has blog/index.html "Zebra title"
has blog/unfinished/index.html "Draft"
has blog/unfinished-sequel/index.html "href=\"$base/blog/unfinished/\""

# A preview on this machine links to itself, not to the published site.
local_url=http://127.0.0.1:1111
build --base-url "$local_url/" >"$work/log" 2>&1 || { cat "$work/log" >&2; fail "--base-url does not build"; }
has index.html "href=\"$local_url/guides/quickstart/\""
has index.html "src=\"$local_url/files/docs/assets/quickstart.gif\""
has guides/index.html "href=\"$local_url/guides/install/\""
found="$(grep -rlF "$base" "$r/out" --include='*.html' || true)"
[ -z "$found" ] || fail "--base-url leaves the published address in: $found"

# refused <name> <text the output must contain> <command that spoils the fixture>
refused() {
  fixture "$1"
  (cd "$r" && eval "$3")
  local out code=0
  out="$(build 2>&1)" || code=$?
  if [ "$code" != 1 ] || [[ "$out" != *"$2"* ]]; then
    fail "$1: exit $code (want 1, saying '$2'):"
    echo "$out" | tail -5 >&2
  fi
}
refused missing-file "docs/install.md: link to gone.md does not resolve" 'echo "[x](gone.md)" >>docs/install.md'
refused missing-anchor "@/guides/install.md#no-such-heading" 'echo "[x](install.md#no-such-heading)" >>docs/quickstart.md'
refused own-anchor "@/guides/install.md#nowhere" 'echo "[x](#nowhere)" >>docs/install.md'
refused outside-the-repository "link to ../../etc/passwd leaves the repository" 'echo "[x](../../etc/passwd)" >>docs/install.md'
refused root-link "link to /install starts at the root" 'echo "[x](/install)" >>docs/install.md'
# A form the builder does not rewrite is still checked in the built pages.
refused anchor-in-html "no such heading: https://noahdgrant.github.io/iof/guides/install/#nowhere" \
  'echo "<a href=\"https://noahdgrant.github.io/iof/guides/install/#nowhere\">x</a>" >>docs/quickstart.md'
refused not-a-site-folder "is not empty and holds no site" 'mkdir out && echo mine >out/notes'
refused titled-link "gone.md" 'echo "[x](gone.md \"t\")" >>docs/install.md'
refused link-to-draft "site/blog/published.md: links the draft site/blog/unfinished.md" \
  'echo "[x](unfinished.md)" >>site/blog/published.md'
refused open-decision "site/blog/published.md: links design/thing/decisions/2026-01-02-open.md, which is not Accepted" \
  'echo "[x](../../design/thing/decisions/2026-01-02-open.md#open)" >>site/blog/published.md'
# A draft is checked too, so it is right before anyone publishes it.
refused open-decision-in-draft "site/blog/unfinished.md: links design/thing/decisions/2026-01-02-open.md, which is not Accepted" \
  'echo "[x](../../design/thing/decisions/2026-01-02-open.md)" >>site/blog/unfinished.md'
refused decision-without-status "site/blog/published.md: links design/thing/decisions/2026-01-01-done.md, which is not Accepted" \
  'echo "# Done" >design/thing/decisions/2026-01-01-done.md'
refused broken-draft "site/blog/unfinished.md: link to gone.md does not resolve" \
  'echo "[x](gone.md)" >>site/blog/unfinished.md'
refused third-party-script "loads https://example.com/t.js from another site" \
  'echo "<script src=\"https://example.com/t.js\"></script>" >>docs/install.md'
refused third-party-image "loads https://example.com/p.gif from another site" \
  'echo "![p](https://example.com/p.gif)" >>docs/install.md'
refused third-party-srcset "loads https://example.com/s.png from another site" \
  'echo "<img alt=\"s\" srcset=\"https://example.com/s.png 2x\">" >>docs/install.md'
refused draft-not-true-or-false "site/blog/unfinished.md: draft must be true or false" \
  'sed -i "s/^draft = true/draft = \"true\"/" site/blog/unfinished.md'
refused misspelt-draft "site/blog/unfinished.md: unknown front matter 'drfat'" \
  'sed -i "s/^draft = true/drfat = true/" site/blog/unfinished.md'
refused no-front-matter "site/blog/unfinished.md: no front matter" 'echo words >site/blog/unfinished.md'
refused bad-front-matter "site/blog/unfinished.md: front matter" 'printf "+++\ntitle =\n+++\n" >site/blog/unfinished.md'
refused no-date "site/blog/published.md: front matter needs a date" 'sed -i "/^date/d" site/blog/published.md'
refused no-title "site/blog/published.md: front matter needs a title" 'sed -i "/^title/d" site/blog/published.md'
refused section-gone "README.md: no section 'Where to start'" 'sed -i "s/^## Where to start/## Start/" README.md'
refused no-introduction "README.md: no introduction" 'sed -i "/^IoF is the fixture/d" README.md'
refused guide-without-title "docs/install.md: does not start with a # title" 'sed -i 1d docs/install.md'

# This repository's own drafts. No post is named, so publishing one changes nothing here.
# Only the --drafts build renders them, so only it checks their rendered links.
r="$work/repository"
"$here/scripts/build-site.sh" --out "$r/out" >"$work/log" 2>&1 ||
  { cat "$work/log" >&2; fail "this repository does not build"; }
"$here/scripts/build-site.sh" --drafts --out "$r/drafts" >"$work/log" 2>&1 ||
  { cat "$work/log" >&2; fail "this repository does not build with its drafts"; }
for post in "$here"/site/blog/*.md; do
  grep -qx 'draft = true' "$post" || continue
  name="$(basename "$post" .md)"
  title="$(sed -n 's/^title = "\(.*\)"$/\1/p' "$post")"
  [ -n "$title" ] || fail "$name: no title to look for"
  [ ! -e "$r/out/blog/$name" ] || fail "the draft $name has a page"
  [ -f "$r/drafts/blog/$name/index.html" ] || fail "the draft $name has no page with --drafts"
  found="$(grep -rlF -e "$title" -e "blog/$name/" "$r/out" --exclude=mermaid.min.js || true)"
  [ -z "$found" ] || fail "the draft $name shows in: $found"
done

if [ "$failures" -ne 0 ]; then
  echo "test-build-site: $failures failure(s)" >&2
  exit 1
fi
echo "build-site: every case passes"
