#!/usr/bin/env bash
# Tests scripts/apt-install.sh with fakes in place of apt, dpkg, sudo and timeout: it gives
# apt the options that give up on a stalled mirror, goes to another mirror when the first
# one stalls or fails to serve, fails at once on any other error, and leaves apt alone when
# the packages are already installed. The fake timeout reports a stall at once, so nothing
# here waits.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/apt-install.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir "$work/bin"
# Each apt-get call adds a line to $FAKE_CALLS: the subcommand, "fallback" or "configured"
# for the sources it was given, then its arguments. A fallback call's sources are kept.
cat >"$work/bin/apt-get" <<'SH'
#!/usr/bin/env bash
command="" mirror=configured
for arg in "$@"; do
  case "$arg" in
    update | install) command=$arg ;;
    Dir::Etc::sourceparts=*)
      mirror=fallback
      cat "${arg#*=}"/*.sources >"$FAKE_SOURCES"
      ;;
  esac
done
[[ " $* " != *" --download-only "* ]] || command=download
echo "$command $mirror $*" >>"$FAKE_CALLS"
# The first FAKE_FAILED_UPDATES updates cannot connect, whatever sources they are given.
if [ "$command" = update ] && [ "$(grep -c '^update ' "$FAKE_CALLS")" -le "${FAKE_FAILED_UPDATES:-0}" ]; then
  echo "E: Connection failed"
  exit 100
fi
# FAKE_<command>_<mirror> says what to print and, after a colon, how to exit.
answer="FAKE_${command}_$mirror"
answer="${!answer:-:0}"
[ -z "${answer%:*}" ] || echo "${answer%:*}"
exit "${answer##*:}"
SH
# timeout <options> <seconds> <command>...: a command that FAKE_STALL names, as
# "<subcommand>_<mirror>", is reported as having run out of time (exit FAKE_STALL_CODE, 124),
# and does not run.
cat >"$work/bin/timeout" <<'SH'
#!/usr/bin/env bash
while [[ $1 == -* ]]; do shift; done
limit=$1
shift
command="" mirror=configured
for arg in "$@"; do
  case "$arg" in
    update | install) command=$arg ;;
    --download-only) download=1 ;;
    Dir::Etc::sourceparts=*) mirror=fallback ;;
  esac
done
[ -z "${download:-}" ] || command=download
echo "$command $limit" >>"$FAKE_LIMITS"
[[ " ${FAKE_STALL:-} " != *" ${command}_$mirror "* ]] || exit "${FAKE_STALL_CODE:-124}"
exec "$@"
SH
cat >"$work/bin/dpkg-query" <<'SH'
#!/usr/bin/env bash
package=${!#}
while read -r name abbrev arch version; do
  [ "$name" != "$package" ] || { echo "$abbrev $arch $version"; found=1; }
done <<<"${FAKE_INSTALLED:-}"
[ -n "${found:-}" ]
SH
printf '#!/bin/sh\necho "${FAKE_ARCH:-amd64}"\n' >"$work/bin/dpkg"
printf '#!/bin/sh\necho "${FAKE_UID:-0}"\n' >"$work/bin/id"
printf '#!/bin/sh\necho "$*" >>"$FAKE_SUDO"\nexec "$@"\n' >"$work/bin/sudo"
printf '#!/bin/sh\necho "$*" >>"$FAKE_SLEEPS"\n' >"$work/bin/sleep"
chmod +x "$work/bin/"*
printf 'ID=ubuntu\nVERSION_CODENAME=noble\n' >"$work/ubuntu"
printf 'ID=debian\nVERSION_CODENAME=bookworm\n' >"$work/debian"

# run [VAR=value]... -- <package>...: sets out, code and calls (the subcommand and sources of
# each apt-get call, comma separated).
run() {
  local env=()
  while [ "$1" != -- ]; do env+=("$1"); shift; done
  shift
  : >"$work/calls" && : >"$work/limits" && : >"$work/sudo" && : >"$work/sources" && : >"$work/sleeps"
  code=0
  out="$(env PATH="$work/bin:$PATH" FAKE_CALLS="$work/calls" FAKE_LIMITS="$work/limits" \
    FAKE_SUDO="$work/sudo" FAKE_SOURCES="$work/sources" \
    FAKE_SLEEPS="$work/sleeps" IOF_APT_OS_RELEASE="$work/ubuntu" \
    IOF_APT_RETRY_WAIT=0 "${env[@]}" "$script" "$@" 2>&1)" || code=$?
  calls="$(cut -d' ' -f1,2 "$work/calls" | paste -sd, -)"
}
fail() { echo "test-apt-install: $1" >&2; echo "$out" >&2; status=1; }
# expect <case> <exit code> <calls>
expect() {
  [ "$code" = "$2" ] || fail "$1: exit $code, want $2"
  [ "$calls" = "$3" ] || fail "$1: apt-get calls '$calls', want '$3'"
}

good='update configured,download configured,install configured'

run -- libfoo libbar
expect "a mirror that answers" 0 "$good"
for option in Acquire::Retries=3 Acquire::http::Timeout=30 Acquire::https::Timeout=30; do
  [ "$(grep -c -- "-o $option " "$work/calls")" = 3 ] || fail "options: not every call has $option"
done
grep -q '^install configured .*--no-download .*--no-install-recommends .*libfoo libbar$' "$work/calls" ||
  fail "the install: want the packages, no recommends and nothing downloaded"
[ "$(paste -sd, "$work/limits")" = "update 60,download 150" ] ||
  fail "limits: got '$(paste -sd, "$work/limits")', want update 60 and download 150, none on the install"

run IOF_APT_UPDATE_LIMIT=5 IOF_APT_DOWNLOAD_LIMIT=7 -- libfoo
[ "$(paste -sd, "$work/limits")" = "update 5,download 7" ] || fail "limits are settable"

run FAKE_STALL=update_configured -- libfoo
expect "a stalled update" 0 'update fallback,download fallback,install fallback'
grep -q 'apt-get update did not finish in 60 seconds' <<<"$out" || fail "a stalled update: not said"
grep -q '^URIs: http://archive.ubuntu.com/ubuntu/$' "$work/sources" || fail "the fallback's address"
grep -q '^Suites: noble noble-updates noble-security$' "$work/sources" || fail "the fallback's suites"
grep -q '^Components: main universe$' "$work/sources" || fail "the fallback's components"

run FAKE_STALL=download_configured -- libfoo
expect "a stalled download" 0 \
  'update configured,update fallback,download fallback,install fallback'

# apt-get update exits 0 when an index does not arrive, and the install then misses it.
run "FAKE_update_configured=W: Failed to fetch http://mirror.invalid/x  Connection timed out:0" \
  "FAKE_download_configured=E: Unable to locate package libfoo:100" -- libfoo
expect "an index that did not arrive" 0 \
  'update configured,download configured,update fallback,download fallback,install fallback'

run "FAKE_STALL=update_configured update_fallback" -- libfoo
expect "every mirror stalled" 1 ''
[ "$(grep -c 'did not finish' <<<"$out")" = 3 ] || fail "every mirror stalled: want three tries said"
grep -q 'apt-install: gave up after 3 tries' <<<"$out" || fail "every mirror stalled: no last message"

# timeout exits 137 when apt ignored it and had to be killed.
run FAKE_STALL=update_configured FAKE_STALL_CODE=137 -- libfoo
expect "a stalled update that had to be killed" 0 'update fallback,download fallback,install fallback'

# Each kind of failure that can pass, on its own, as apt words it.
url='http://mirror.invalid/ubuntu/x'
for failure in \
  "E: Failed to fetch $url  Could not connect to mirror.invalid:80 (192.0.2.1)" \
  "E: Failed to fetch $url  Unable to connect to mirror.invalid:http:" \
  "E: Failed to fetch $url  Connection timed out [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  Connection failed [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  Connection reset by peer [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  Error reading from server [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  Temporary failure resolving 'mirror.invalid'" \
  "E: Failed to fetch $url  429  Too Many Requests [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  500  Internal Server Error [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  502  Bad Gateway [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  503  Service Unavailable [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  504  Gateway Timeout [IP: 192.0.2.1 80]" \
  "E: Failed to fetch $url  Hash Sum mismatch" \
  "E: Failed to fetch $url  File has unexpected size (1 != 2)." \
  "E: Failed to fetch $url  Mirror sync in progress?" \
  "E: Could not get lock /var/lib/apt/lists/lock. It is held by process 1 (apt-get)"; do
  run "FAKE_update_configured=$failure:100" -- libfoo
  expect "$failure" 0 'update configured,update fallback,download fallback,install fallback'
done

# A mirror that refuses, or does not have the file, will answer the same again.
for failure in "401  Unauthorized" "403  Forbidden" "404  Not Found"; do
  run "FAKE_download_configured=E: Failed to fetch $url  $failure [IP: 192.0.2.1 80]:100" -- libfoo
  expect "$failure" 100 'update configured,download configured'
done
run "FAKE_update_configured=W: Failed to fetch $url  404  Not Found
W: Some index files failed to download. They have been ignored, or old ones used instead.:0" \
  "FAKE_download_configured=E: Unable to locate package nosuch:100" -- nosuch
expect "no such package, beside a source that answers 404" 100 'update configured,download configured'

# The third try is the machine's own sources again, and each wait is twice the one before.
run FAKE_FAILED_UPDATES=2 IOF_APT_RETRY_WAIT= -- libfoo
expect "a mirror that answers on the third try" 0 \
  'update configured,update fallback,update configured,download configured,install configured'
[ "$(paste -sd, "$work/sleeps")" = "5,10" ] ||
  fail "waits: got '$(paste -sd, "$work/sleeps")', want 5 then 10"

run "FAKE_download_configured=E: Unable to locate package nosuch:100" -- nosuch
expect "a package that does not exist" 100 'update configured,download configured'

run "FAKE_update_configured=E: The repository is not signed.:100" -- libfoo
expect "an update refused" 100 'update configured'

run "FAKE_install_configured=E: Sub-process dpkg returned an error:100" -- libfoo
expect "a failed install" 100 "$good"

# Debian's mirror is a content network with no second name, so the same one is tried again.
run IOF_APT_OS_RELEASE="$work/debian" FAKE_STALL=update_configured -- libfoo
expect "a stall on Debian" 1 ''
run FAKE_ARCH=arm64 FAKE_STALL=update_configured -- libfoo
expect "a stall on arm64, which archive.ubuntu.com does not serve" 1 ''

run 'FAKE_INSTALLED=libfoo ii amd64 1.0
tzdata ii all 2.0' -- libfoo tzdata=2.0
expect "packages already installed" 0 ''
grep -q 'already installed' <<<"$out" || fail "packages already installed: not said"

run 'FAKE_INSTALLED=libfoo ii amd64 1.0' -- libfoo=2.0
expect "another version installed" 0 "$good"
run 'FAKE_INSTALLED=libfoo ii i386 1.0' -- libfoo
expect "installed for another architecture only" 0 "$good"
run 'FAKE_INSTALLED=libfoo rc amd64 1.0' -- libfoo
expect "removed, with its settings left" 0 "$good"

run FAKE_UID=1000 -- libfoo
expect "not root" 0 "$good"
[ "$(wc -l <"$work/sudo")" = 3 ] || fail "not root: want each apt-get call through sudo"
run -- libfoo
[ ! -s "$work/sudo" ] || fail "root: used sudo"

run --
expect "no package" 2 ''
run -- -o libfoo
expect "an option as a package" 2 ''

[ "$status" != 0 ] || echo "apt-install: every case passes"
exit "$status"
