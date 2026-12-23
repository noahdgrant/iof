#!/usr/bin/env bash
# Runs the load harness, iof-load, on a scenario against servers it starts for the run
# (IOF-248, IOF-249): one iof-server on a SQLite file, or several copies on one PostgreSQL
# database, each on a port of its own on this machine, and writes the results file. The
# copies sign with the shared test key 1 of protocol/vectors. scripts/test-load.sh runs it
# on small fleets, and the release workflow on server/iof-load/scenarios/release.toml and,
# with each copy's CPU capped, on capacity.toml (IOF-408).
#
# Usage:
#   scripts/load.sh [<options>] <bin folder> <scenario> <results> sqlite
#   scripts/load.sh [<options>] <bin folder> <scenario> <results> postgres <database URL> <copies>
#
# Options:
#   --cpu-quota <share>  Run each copy in a systemd scope of its own, iof-copy-<n>.scope, held
#                        to that share of a CPU, such as 50%, and put how the quota held each
#                        back, from its cgroup's cpu.stat, in the results. The scope is the
#                        user's systemd manager's, unless --uid is given.
#   --uid <user>         Make the scopes with sudo in the system's manager, which a runner
#                        with no user manager needs, and run each copy as <user>.
#   --plugin <file>      Install that plugin component in the copies, on, for a scenario whose
#                        webhook endpoint and plugin receive the check-in events (`receivers`).
#                        The harness grants it the events. The copies send webhooks either way.
#
# The bin folder holds the iof-server and iof-load programs. The PostgreSQL database is
# empty, and the run leaves its tables there.
set -euo pipefail
usage="usage: scripts/load.sh [--cpu-quota <share> [--uid <user>]] [--plugin <file>] <bin folder> <scenario> <results> sqlite | postgres <database URL> <copies>"
quota="" uid="" plugin=""
while [ $# -gt 0 ]; do
  case "$1" in
    --cpu-quota)
      [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
      quota=$2
      shift 2
      ;;
    --uid)
      [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
      uid=$2
      shift 2
      ;;
    --plugin)
      [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
      plugin=$2
      shift 2
      ;;
    *) break ;;
  esac
done
[[ -z $quota || $quota =~ ^[1-9][0-9]*%$ ]] || { echo "load: --cpu-quota is a share such as 50%" >&2; exit 2; }
[ -z "$uid" ] || [ -n "$quota" ] || { echo "load: --uid needs --cpu-quota" >&2; exit 2; }
if [ $# -lt 4 ]; then
  echo "$usage" >&2
  exit 2
fi
bin=$1 scenario=$2 results=$3 database=$4
case "$database" in
  sqlite)
    [ $# = 4 ] || { echo "$usage" >&2; exit 2; }
    copies=1
    ;;
  postgres)
    [ $# = 6 ] || { echo "$usage" >&2; exit 2; }
    url=$5 copies=$6
    [[ $copies =~ ^[1-9][0-9]*$ ]] || { echo "load: copies must be a number above 0" >&2; exit 2; }
    ;;
  *)
    echo "$usage" >&2
    exit 2
    ;;
esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
# scope: the command that runs a copy in a scope of its own, and the systemctl that sees it.
scope=() systemctl=()
if [ -n "$quota" ] && [ -n "$uid" ]; then
  scope=(sudo systemd-run --quiet --scope --uid="$uid" -p CPUQuota="$quota")
  systemctl=(sudo systemctl)
elif [ -n "$quota" ]; then
  scope=(systemd-run --quiet --user --scope -p CPUQuota="$quota")
  systemctl=(systemctl --user)
fi
pids=() units=()
cleanup() {
  local pid unit
  # Under sudo the process started here is root's, so stopping the scope stops the copy.
  for unit in "${units[@]}"; do
    "${systemctl[@]}" stop "$unit" 2>/dev/null || true
  done
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  rm -rf "$work"
}
trap cleanup EXIT

# secret <name> <file to copy>: a file only its owner can read, as the server wants.
secret() {
  install -m 600 "$2" "$work/$1"
}
secret signing.pem "$root/protocol/vectors/keys/key-1-private.pem"
# A full report declares every flag and gives its state: some tens of bytes a flag for the
# harness's names, a third more in base64. The limit leaves room for the scenario's flags.
flags="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["flags"])' "$scenario")"
max_body_bytes=$((65536 + 256 * flags))
# Every simulated device checks in from this machine, so the rate limit, which counts each
# peer's requests, is one the fleet never reaches.
{
  printf 'listen = "127.0.0.1:0"\ninsecure_http = true\nmax_body_bytes = %s\n' "$max_body_bytes"
  printf 'request_timeout_seconds = 60\ndatabase_wait_ms = 20000\nrate_limit_requests = 1000000000\nrate_limit_window_seconds = 1\n'
  if [ "$database" = sqlite ]; then
    printf 'database = "%s"\n' "$work/iof.db"
  else
    printf '%s' "$url" >"$work/url"
    secret postgres-url "$work/url"
    printf 'postgres.url_file = "%s"\npostgres.connections = %s\npostgres.stop_notice_seconds = 0\n' \
      "$work/postgres-url" 8
  fi
  # Deliveries to the harness's own endpoint on this machine, which a scenario with
  # receivers registers. One attempt each, kept for the run.
  printf '[webhooks]\ntimeout_seconds = 10\nattempts = 1\nfirst_retry_seconds = 1\nkeep_seconds = 3600\nallow_http = true\n'
  printf '[signer]\nkind = "file"\npath = "%s"\nkey_id = 1\n' "$work/signing.pem"
  if [ -n "$plugin" ]; then
    install -m 644 "$plugin" "$work/receiver.wasm"
    printf '[[plugins]]\nfile = "%s"\nname = "load-receiver"\nenabled = true\n' "$work/receiver.wasm"
  fi
} >"$work/iof.toml"
"$bin/iof-server" init "$work/iof.toml" load-operator >"$work/operator-key"


servers=()
for copy in $(seq "$copies"); do
  log="$work/server-$copy.log"
  unit="iof-copy-$copy.scope"
  if [ -n "$quota" ]; then
    # A scope of that name left failed by an earlier run would refuse this one.
    "${systemctl[@]}" reset-failed "$unit" 2>/dev/null || true
    units+=("$unit")
    "${scope[@]}" --unit="$unit" "$bin/iof-server" serve "$work/iof.toml" 2>"$log" &
  else
    "$bin/iof-server" serve "$work/iof.toml" 2>"$log" &
  fi
  pids+=("$!")
  address=""
  for _ in $(seq 600); do
    address="$(sed -n 's|^iof-server: serving \(http://.*\)$|\1|p' "$log")"
    [ -z "$address" ] || break
    # Not `kill -0`, which fails on a live process of root's, as sudo is under --uid.
    [ -d "/proc/${pids[-1]}" ] || break
    sleep 0.1
  done
  if [ -z "$address" ]; then
    echo "load: copy $copy of iof-server did not start:" >&2
    cat "$log" >&2
    exit 1
  fi
  if [ -z "$quota" ]; then
    servers+=(--server "$address" --server-pid "${pids[-1]}")
    continue
  fi
  # The scope holds the copy alone; with sudo, the process started here is sudo's.
  group="$("${systemctl[@]}" show -p ControlGroup --value "$unit")"
  cgroup="/sys/fs/cgroup$group"
  pid="$(head -n 1 "$cgroup/cgroup.procs" 2>/dev/null || true)"
  if [ -z "$group" ] || [ -z "$pid" ]; then
    echo "load: copy $copy of iof-server has no process in $unit" >&2
    exit 1
  fi
  [ -r "$cgroup/cpu.stat" ] || { echo "load: cannot read $cgroup/cpu.stat" >&2; exit 1; }
  servers+=(--server "$address" --server-pid "$pid" --server-cgroup "$cgroup")
done

if [ "$database" = sqlite ]; then
  measured=(--sqlite "$work/iof.db")
else
  measured=(--postgres-url-file "$work/postgres-url")
fi
received=()
[ -z "$plugin" ] || received=(--plugin load-receiver)
status=0
"$bin/iof-load" run --scenario "$scenario" --operator-key-file "$work/operator-key" \
  "${servers[@]}" "${measured[@]}" "${received[@]}" --results "$results" || status=$?
if [ "$status" != 0 ]; then
  for copy in $(seq "$copies"); do
    echo "load: what copy $copy of iof-server said:" >&2
    tail -n 50 "$work/server-$copy.log" >&2
  done
  exit "$status"
fi
