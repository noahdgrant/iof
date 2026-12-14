#!/usr/bin/env bash
# The one Python environment the checks share, in every checkout: IOF_PYTHON_ENV, or
# iof/venv in the XDG data directory, beside the Zephyr workspace. Installs the
# requirements files it is given into it, and prints the folder that holds its python.
#
# Usage: scripts/python-env.sh <requirements.txt>...
set -euo pipefail
venv="${IOF_PYTHON_ENV:-${XDG_DATA_HOME:-$HOME/.local/share}/iof/venv}"
mkdir -p "$(dirname "$venv")"
# Several checkouts may run their checks at once.
if command -v flock >/dev/null; then
  exec 9>"$venv.lock"
  flock 9
fi
# A new Python on the system leaves the old environment without its packages, pip among
# them, and it is then made again.
if ! "$venv/bin/python" -m pip --version >/dev/null 2>&1; then
  # The first python3 on PATH may be one without venv, such as another tool's environment,
  # and this environment's own is the broken one.
  python=""
  for candidate in $(type -ap python3); do
    [[ "$candidate" != "$venv"/* ]] || continue
    if "$candidate" -c 'import venv, ensurepip' 2>/dev/null; then
      python="$candidate"
      break
    fi
  done
  if [ -z "$python" ]; then
    echo "scripts/python-env.sh: no python3 on PATH has venv and ensurepip (python3-venv on Debian and Ubuntu)" >&2
    exit 1
  fi
  "$python" -m venv --clear "$venv"
fi
# A pinned package that is already there costs no network. pip checks the hashes of a file
# that has them.
for requirements in "$@"; do
  "$venv/bin/python" -m pip install --quiet --disable-pip-version-check -r "$requirements" >&2
done
echo "$venv/bin"
