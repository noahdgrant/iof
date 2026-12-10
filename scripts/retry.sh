#!/usr/bin/env bash
# Runs a command that downloads, and runs it again when it fails in a way that passes on its
# own, so that one dropped connection or one bad answer from a server does not fail a good
# commit. Each script that downloads with a tool that has no retry setting of its own, such
# as git, west or docker, goes through here; a tool that has one gets it from
# scripts/network-retries.env instead.
#
#   scripts/retry.sh <command> [<argument>...]
#   . scripts/retry.sh; retry <command> [<argument>...]   (which can run the caller's functions)
#
# The command's output is shown as it runs. A failure is tried again only when what the
# command said on stderr names a failure that can pass (`retry_passing` below): a dropped,
# refused, reset or timed-out connection, a name that cannot be resolved for now, or an
# HTTP 408, 429 or 5xx. Any other failure, a 404 or a wrong checksum among them, fails at
# once. It tries IOF_RETRY_TRIES times in all (4), waiting IOF_RETRY_WAIT seconds before the
# second try (5) and twice as long before each one after, and says each failure on stderr.
# The command must be safe to run again after it failed.
#
# Exits, or returns, as the command's last try did; 2 on bad usage.

# What a failure that can pass leaves on stderr, as curl, wget, git, cargo, pip, Docker,
# CMake's downloads and Node's say it, matched with no regard to case.
retry_passing='could not resolve host|temporary failure in name resolution|EAI_AGAIN'
retry_passing+="|couldn't connect|could not connect|failed to connect|unable to connect"
retry_passing+='|connection refused|ECONNREFUSED|connection reset|ECONNRESET'
retry_passing+='|timed out|timeout was reached|ETIMEDOUT|i/o timeout|Client\.Timeout exceeded'
retry_passing+='|TLS handshake timeout|early EOF|unexpected EOF|unexpected disconnect'
retry_passing+='|remote end hung up unexpectedly|was not closed cleanly|socket hang up|empty reply from server'
retry_passing+='|server returned nothing|failure when receiving data|GnuTLS recv error'
retry_passing+='|SSL_ERROR_SYSCALL|too many requests|toomanyrequests|internal server error'
retry_passing+='|bad gateway|service unavailable|gateway time-?out'
retry_passing+='|(HTTP(/[0-9.]+)?|returned error:|returned code|ERROR|got|status:?|\[) ?(408|429|5[0-9][0-9])([^0-9]|$)'
retry_passing+='|too many (408|429|5[0-9][0-9]) error responses'

# retry <command> [<argument>...]: runs it as the top of this file says.
retry() {
  if [ $# -eq 0 ]; then
    echo "usage: retry <command> [<argument>...]" >&2
    return 2
  fi
  local tries=${IOF_RETRY_TRIES:-4} wait=${IOF_RETRY_WAIT:-5} try code log passing
  log="$(mktemp)"
  for ((try = 1; ; try++)); do
    # The command's stdout goes where the caller's goes; its stderr to the caller's stderr
    # and to the log. Its exit status is written to a file of its own, as the pipe's is tee's.
    { { if "$@" 2>&1 1>&3 3>&-; then code=0; else code=$?; fi
        echo "$code" >"$log.code"; } | tee "$log" >&2 3>&-; } 3>&1
    code="$(cat "$log.code")"
    passing="$(grep -oiE -m 1 "$retry_passing" "$log" | head -n 1 || true)"
    if [ "$code" = 0 ] || [ -z "$passing" ] || [ "$try" -ge "$tries" ]; then
      [ "$code" = 0 ] || [ -z "$passing" ] || echo "retry: gave up after $tries tries: $*" >&2
      rm -f "$log" "$log.code"
      return "$code"
    fi
    echo "retry: try $try of $tries failed (exit $code, \"$passing\"); trying again in ${wait}s: $*" >&2
    sleep "$wait"
    wait=$((wait * 2))
  done
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -uo pipefail
  retry "$@"
fi
