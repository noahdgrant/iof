#!/usr/bin/env bash
# Installs Debian or Ubuntu packages, with no recommended ones, without letting a stalled
# mirror hang the caller. Every install in CI and in the images the checks build goes
# through here (scripts/check-ci-installs.py).
#
#   scripts/apt-install.sh <package>[=<version>]...
#
# Packages already installed are left alone, with no request. Otherwise apt gives up on a
# silent connection after 30 seconds and tries it 3 more times, and a mirror that only
# trickles is cut off: apt-get update after IOF_APT_UPDATE_LIMIT seconds (60) and the
# download after IOF_APT_DOWNLOAD_LIMIT (150). The install itself, which downloads
# nothing, is never cut off. A stall, or a failure that can pass (`passing` below), is tried
# again, three tries in all, IOF_APT_RETRY_WAIT seconds before the second (5), doubled before
# the third. On Ubuntu for x86 the second try uses archive.ubuntu.com instead of the
# machine's own sources. Any other failure, a 401, 403 or 404 among them, fails at once. It
# uses sudo when not root.
#
# Exits 0 with the packages installed, 1 when it gave up, 2 on bad usage, and otherwise as
# apt-get did.
set -euo pipefail
if [ $# -eq 0 ] || [[ " $*" == *" -"* ]]; then
  echo "usage: scripts/apt-install.sh <package>[=<version>]..." >&2
  exit 2
fi

arch="$(dpkg --print-architecture)"
installed() {
  local name=${1%%=*} version="" state of have
  [[ $1 != *=* ]] || version=${1#*=}
  while read -r state of have; do
    [[ $state == ii && ($of == "$arch" || $of == all) ]] || continue
    [[ -n $version && $have != "$version" ]] || return 0
  done < <(dpkg-query -W -f='${db:Status-Abbrev} ${Architecture} ${Version}\n' "$name" 2>/dev/null)
  return 1
}
missing=false
for package in "$@"; do installed "$package" || missing=true; done
if ! "$missing"; then
  echo "apt-install: already installed: $*"
  exit 0
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
chmod 755 "$work"
root=()
[ "$(id -u)" -eq 0 ] || root=(sudo)
root+=(env DEBIAN_FRONTEND=noninteractive LC_ALL=C)
options=(-o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)

# The other mirror, as sources of its own, so the machine's are left as they are.
fallback=()
# shellcheck source=/dev/null
. "${IOF_APT_OS_RELEASE:-/etc/os-release}"
if [[ $ID == ubuntu && ($arch == amd64 || $arch == i386) ]]; then
  mkdir "$work/sources"
  cat >"$work/sources/fallback.sources" <<EOF
Types: deb
URIs: http://archive.ubuntu.com/ubuntu/
Suites: $VERSION_CODENAME $VERSION_CODENAME-updates $VERSION_CODENAME-security
Components: main universe
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
EOF
  fallback=(-o Dir::Etc::sourcelist=/dev/null -o "Dir::Etc::sourceparts=$work/sources")
fi

# limited <seconds> <what> <apt-get arguments>...: apt-get, cut off after those seconds,
# its output also added to the try's log.
limited() {
  local limit=$1 what=$2 code=0
  shift 2
  "${root[@]}" timeout --kill-after=10 "$limit" apt-get "${options[@]}" "${sources[@]}" "$@" 2>&1 |
    tee -a "$work/log" || code=$?
  if [ "$code" = 124 ] || [ "$code" = 137 ]; then
    echo "apt-install: $what did not finish in $limit seconds: the mirror is stalled" |
      tee -a "$work/log" >&2
  fi
  return "$code"
}
# What a stall, or a mirror that cannot serve now, leaves in the log: the cause, not apt's
# "Failed to fetch", which it also says of a file the mirror refuses or does not have.
passing='the mirror is stalled'
passing+='|Could not connect|Unable to connect|Connection timed out|Connection failed'
passing+='|Connection reset by peer|Error reading from server|Temporary failure resolving'
passing+='|  (429|500|502|503|504)  '
passing+='|Hash Sum mismatch|File has unexpected size|Mirror sync in progress|Could not get lock'

wait=${IOF_APT_RETRY_WAIT:-5}
for try in 1 2 3; do
  sources=()
  [ "$try" != 2 ] || sources=("${fallback[@]}")
  : >"$work/log"
  code=0
  limited "${IOF_APT_UPDATE_LIMIT:-60}" "apt-get update" update &&
    limited "${IOF_APT_DOWNLOAD_LIMIT:-150}" "the download" \
      install -y --download-only --no-install-recommends "$@" || code=$?
  if [ "$code" = 0 ]; then
    "${root[@]}" apt-get "${options[@]}" "${sources[@]}" \
      install -y --no-download --no-install-recommends "$@"
    exit
  fi
  grep -qE "$passing" "$work/log" || exit "$code"
  [ "$try" != 3 ] || break
  echo "apt-install: try $try of 3 failed; trying again in ${wait}s" >&2
  sleep "$wait"
  wait=$((wait * 2))
done
echo "apt-install: gave up after 3 tries to install: $*" >&2
exit 1
