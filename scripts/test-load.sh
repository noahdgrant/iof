#!/usr/bin/env bash
# Tests the load harness, iof-load, end to end (IOF-248, IOF-249): it runs two small fleets of
# different sizes and patterns through scripts/load.sh, one against a server on SQLite and one
# against three copies on PostgreSQL, and reads each fleet's size and pattern and every
# measure back from its results with scripts/load-table.py, which fails on a missing measure
# or a failed check-in. PostgreSQL runs in Docker; without Docker that fleet is not run,
# which fails in CI.
#
# Usage: scripts/test-load.sh <folder of the iof-server and iof-load programs>
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
fail() { echo "test-load: $1" >&2; exit 1; }
bin="${1:?usage: scripts/test-load.sh <folder of the iof-server and iof-load programs>}"
work="$(mktemp -d)"
container=""
cleanup() {
  [ -z "$container" ] || docker rm -fv "$container" >/dev/null
  rm -rf "$work"
}
trap cleanup EXIT
scenarios=server/iof-load/scenarios

# check <scenario> <results> <database> <copies>: the results name the scenario's fleet and
# the servers it ran against, and hold every measure.
check() {
  python3 - "$@" <<'EOF' || fail "the results of $1 are not its fleet's: $(cat "$2")"
import json, sys, tomllib
scenario = tomllib.load(open(sys.argv[1], "rb"))
results = json.load(open(sys.argv[2]))
assert results["scenario"] == scenario, (results["scenario"], scenario)
assert results["servers"] == {"database": sys.argv[3], "copies": int(sys.argv[4])}, results["servers"]
assert len(results["server"]["copies"]) == int(sys.argv[4]), results["server"]
assert results["disable"]["devices"] == scenario["devices"], results["disable"]
EOF
  scripts/load-table.py test "$2" >"$work/section.md" || fail "the results of $1 lack a measure"
}

scripts/load.sh "$bin" "$scenarios/small-sqlite.toml" "$work/sqlite.json" sqlite
check "$scenarios/small-sqlite.toml" "$work/sqlite.json" sqlite 1

if ! docker info >/dev/null 2>&1; then
  [ -z "${CI:-}" ] || fail "Docker is not running, so CI would not run the harness on PostgreSQL"
  pass_not_kept "The harness was not run on PostgreSQL: Docker is not running"
  exit 0
fi
# PostgreSQL 17, the image of scripts/checks/postgres/run.
image=postgres@sha256:cc4e2396139bef278ab10859a6c70354cdf388d845381a01ca0aadce12f104c0
scripts/retry.sh docker pull -q "$image" >/dev/null
container="$(docker run -d --rm -e POSTGRES_PASSWORD=iof -e POSTGRES_DB=iof_load \
  -p 127.0.0.1::5432 "$image" -c fsync=off)"
port="$(docker port "$container" 5432/tcp | head -n 1 | sed 's/.*://')"
# The image's first start runs a server on its socket only, then the one that stays.
for _ in $(seq 60); do
  docker exec "$container" pg_isready -q -h 127.0.0.1 && break
  sleep 1
done
docker exec "$container" pg_isready -q -h 127.0.0.1
scripts/load.sh "$bin" "$scenarios/small-postgres.toml" "$work/postgres.json" \
  postgres "postgres://postgres:iof@127.0.0.1:$port/iof_load" 3
check "$scenarios/small-postgres.toml" "$work/postgres.json" postgres 3

# The same fleet with each copy in a scope made with sudo, as the release's capacity gate runs
# them. The quota is loose: this shows that the copies start and are measured, not their ceiling.
if [ -d /run/systemd/system ] && sudo -n true 2>/dev/null; then
  docker exec "$container" createdb -U postgres iof_load_scopes
  scripts/load.sh --cpu-quota 100% --uid "$(id -un)" "$bin" "$scenarios/small-postgres.toml" \
    "$work/scopes.json" postgres "postgres://postgres:iof@127.0.0.1:$port/iof_load_scopes" 3
  check "$scenarios/small-postgres.toml" "$work/scopes.json" postgres 3
  python3 -c 'import json, sys
assert all(copy["throttling"]["periods"] > 0 for copy in json.load(open(sys.argv[1]))["server"]["copies"])' \
    "$work/scopes.json" || fail "the copies' scopes counted no CPU periods"
elif [ -n "${CI:-}" ]; then
  fail "CI has no systemd or no sudo without a password, so it would not run the copies in scopes"
else
  echo "load: the copies were not run in scopes made with sudo, which needs systemd and sudo without a password; CI runs them"
fi
echo "load: two fleets ran, one on SQLite and one on three copies on PostgreSQL, and each result holds its fleet and every measure"
