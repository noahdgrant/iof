#!/usr/bin/env bash
# Builds the project website (site/README.md) with Zola and checks its links.
#
#   scripts/build-site.sh [--drafts] [--base-url URL] [--out DIR] [--root DIR]
#
# --drafts shows the posts marked as drafts, to review them; never use it to publish.
# --base-url builds for another address, such as a server on this machine. --out is where
# the site goes (site/public), and --root the repository built (this one).
#
# The tools below are downloaded once into IOF_SITE_TOOLS (~/.cache/iof-site) and checked
# against their checksums (scripts/fetch-pinned.py). Exits 0 when the site is built and its
# links hold, 3 when a tool could not be downloaded for want of the network, or there is no
# Zola for this machine, and otherwise 1.
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"

# Zola, one static program with no Node build, and Mermaid, which draws the diagrams that
# GitHub draws in the same Markdown. The site serves Mermaid itself.
zola_version=0.23.6
mermaid_version=11.17.2
mermaid_sha=6ad2f42c3fc26bbf9e45cbb6d11898972573ea52b33a5f4ff51952899f950ffd
case "$(uname -sm)" in
  "Linux x86_64") zola_target=x86_64-unknown-linux-musl zola_sha=7d77a4220a4f699cba2fc0e0c7859f780e887e269159ad4fab90e11ea16c906f ;;
  "Linux aarch64") zola_target=aarch64-unknown-linux-gnu zola_sha=266448fffbf7c7004ca399d0e76dd699541771096d8a42aede98cebe2a029d02 ;;
  *)
    echo "scripts/build-site.sh: no pinned Zola for $(uname -sm)" >&2
    exit 3
    ;;
esac

root="$scripts/.." out="" base_url="" drafts=()
while [ $# -gt 0 ]; do
  case "$1" in
    --drafts) drafts=(--drafts) ;;
    --base-url) base_url="${2:?--base-url needs a URL}"; shift ;;
    --out) out="${2:?--out needs a directory}"; shift ;;
    --root) root="${2:?--root needs a directory}"; shift ;;
    *)
      echo "usage: scripts/build-site.sh [--drafts] [--base-url URL] [--out DIR] [--root DIR]" >&2
      exit 1
      ;;
  esac
  shift
done
root="$(cd "$root" && pwd)"
out="$(realpath -m "${out:-$root/site/public}")"

tools="${IOF_SITE_TOOLS:-$HOME/.cache/iof-site}"
zola_archive="$tools/zola-$zola_version-$zola_target.tar.gz"
"$scripts/fetch-pinned.py" \
  "https://github.com/getzola/zola/releases/download/v$zola_version/zola-v$zola_version-$zola_target.tar.gz" \
  "$zola_sha" "$zola_archive"
mermaid_archive="$tools/mermaid-$mermaid_version.tgz"
"$scripts/fetch-pinned.py" "https://registry.npmjs.org/mermaid/-/mermaid-$mermaid_version.tgz" \
  "$mermaid_sha" "$mermaid_archive"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/tools" "$work/stage"
tar -xzf "$zola_archive" -C "$work/tools" zola
tar -xzf "$mermaid_archive" -C "$work/tools" package/dist/mermaid.min.js package/LICENSE

base_url="$(python3 "$scripts/build-site.py" "$root" "$work/stage" --base-url "$base_url" "${drafts[@]}")"
cp "$work/tools/package/dist/mermaid.min.js" "$work/stage/static/"
cp "$work/tools/package/LICENSE" "$work/stage/static/mermaid.LICENSE.txt"
# Zola replaces the output directory, so refuse one that holds anything but a site.
if [ -d "$out" ] && [ -n "$(ls -A "$out")" ] && [ ! -f "$out/index.html" ]; then
  echo "scripts/build-site.sh: $out is not empty and holds no site, so it is left alone" >&2
  exit 1
fi
"$work/tools/zola" --root "$work/stage" build --output-dir "$out" --force "${drafts[@]}" || exit 1
python3 "$scripts/check-site-links.py" "$out" "$base_url"
