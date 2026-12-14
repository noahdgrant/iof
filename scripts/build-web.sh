#!/usr/bin/env bash
# Builds the web application (web/) into server/iof-server/web-dist, where iof-server
# embeds it from when it is compiled. Needs no Node.js on the machine: it uses the one
# scripts/fetch-node.sh gets, kept under IOF_WEB_TOOLS (~/.cache/iof-web).
#
#   scripts/build-web.sh [npm script...]
#
# The npm scripts named, such as lint and test, run after the install and before the build.
set -euo pipefail
cd "$(dirname "$0")/.."
bin="$(scripts/fetch-node.sh "${IOF_WEB_TOOLS:-$HOME/.cache/iof-web}")"
export PATH="$bin:$PATH"
cd web
# No package's install script runs. A download is tried again as scripts/retry.sh says.
../scripts/retry.sh npm ci --ignore-scripts --no-fund --no-audit
for script in "$@" build; do
  npm run "$script"
done
