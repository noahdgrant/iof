#!/usr/bin/env bash
# Tests scripts/capacity-gate.py, the release's capacity gate (IOF-408), on sample results of
# one copy and of three: three that answer 1.5 times one pass, and fewer fail; an answer other
# than 200 or 503 fails; a one copy that collapsed fails; a one copy not throttled, or three under their quota, fails while the
# runner had CPU to spare and is inconclusive when PostgreSQL and the harness used it. It also
# checks that the release workflow runs the capacity scenario on one copy and on three, each
# under a CPU quota, and the gate after them.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-capacity-gate: $1" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gate=scripts/capacity-gate.py

# results <file> <copies> <per second> <throttled share> <busy CPUs> [<key>=<JSON>...]: a
# results file as iof-load writes it, on a runner of 4 CPUs whose copies each kept half a CPU
# busy. Each key, dotted, is set to its value after.
results() {
  python3 - "$@" <<'EOF'
import json, sys
path, copies, per_second, share, busy = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4]), float(sys.argv[5])
results = {
    "scenario": {"name": "capacity", "devices": 15000, "flags": 2, "interval_seconds": 10,
                 "changing_share": 0.0, "reconnecting_share": 0.0, "gap_seconds": 0,
                 "disable_after_seconds": 30, "duration_seconds": 90, "overload": True},
    "servers": {"copies": copies, "database": "postgres"},
    "machine": {"cpus": 4, "cpu_model": "Test CPU", "memory_bytes": 17179869184},
    "check_ins": {"count": int(per_second * 90), "failed": 0, "refused": 5000, "late": 900,
                  "per_second": per_second,
                  "latency_ms": {"median": 900.0, "p99": 4000.0, "p99_9": 9000.0}},
    "disable": {"seconds": None, "devices": 0},
    "server": {"copies": [{"cpu_seconds": 45.0, "cpu_cores": 0.5, "peak_memory_bytes": 52428800,
                           "throttling": {"periods": 900, "throttled_periods": int(900 * share),
                                          "throttled_usec": 4000000}} for _ in range(copies)],
               "database_bytes": 104857600},
    "cpu": {"busy_cores": busy, "harness_cores": 0.4},
}
for change in sys.argv[6:]:
    key, value = change.split("=", 1)
    *parents, last = key.split(".")
    at = results
    for part in parents:
        at = at[int(part)] if isinstance(at, list) else at[part]
    at[last] = json.loads(value)
json.dump(results, open(path, "w"))
EOF
}

# verdict <case> <status> <message> <one> <three>: the gate exits <status> and says <message>.
verdict() {
  local case=$1 want=$2 message=$3 status=0
  "$gate" "$4" "$5" >"$work/out" 2>&1 || status=$?
  [ "$status" = "$want" ] || fail "$case: it exited $status, not $want: $(cat "$work/out")"
  grep -qF -- "$message" "$work/out" || fail "$case: it did not say \"$message\": $(cat "$work/out")"
}

# One copy at its quota on a runner with CPU to spare, and three that each are too.
results "$work/one.json" 1 300 0.9 1.5
results "$work/three.json" 3 600 0.9 3
verdict "three at twice one" 0 "600.0, 2.00 times as many" "$work/one.json" "$work/three.json"
results "$work/edge.json" 3 450 0.9 3
verdict "three at 1.5 times one" 0 "1.50 times as many" "$work/one.json" "$work/edge.json"

results "$work/slow.json" 3 400 0.9 3
verdict "three under 1.5 times one" 1 "1.33 times one copy's 300.0, under 1.5" \
  "$work/one.json" "$work/slow.json"
# One copy that collapsed under what it was offered makes three look better, and fails.
results "$work/collapsed-one.json" 1 25 0.9 1.5
verdict "one copy that collapsed" 1 "over 6: the one copy answered less than a copy can" \
  "$work/collapsed-one.json" "$work/three.json"
results "$work/none-one.json" 1 0 0.9 1.5
verdict "one copy that answered nothing" 1 "the one copy answered less than a copy can" \
  "$work/none-one.json" "$work/three.json"
results "$work/busy-one-copy.json" 1 125 0.9 1.5
verdict "one copy that spent some of its CPU refusing" 0 "4.80 times as many" \
  "$work/busy-one-copy.json" "$work/three.json"
results "$work/failed.json" 3 600 0.9 3 check_ins.failed=2
verdict "an answer other than 200 or 503" 1 "3 copies: 2 check-ins got an answer other than 200 or 503" \
  "$work/one.json" "$work/failed.json"

# The one copy not throttled: it fails with CPU to spare, and is inconclusive without.
results "$work/idle-one.json" 1 300 0.1 1.5
verdict "one copy not throttled" 1 "not a copy's ceiling, and the runner had CPU to spare" \
  "$work/idle-one.json" "$work/three.json"
results "$work/busy-one.json" 1 300 0.1 3.9
verdict "one copy not throttled on a busy runner" 3 "the runner, not the server, limited the run" \
  "$work/busy-one.json" "$work/three.json"

# Three under their quota, as when they wait on a turn they share: it fails with CPU to spare
# even when they answer enough, and is inconclusive when PostgreSQL and the harness used it.
results "$work/waiting.json" 3 330 0.05 1.6
verdict "three waiting with CPU to spare" 1 "something other than CPU limits the copies" \
  "$work/one.json" "$work/waiting.json"
results "$work/waiting-enough.json" 3 600 0.05 1.6
verdict "three waiting that answer enough" 1 "copies 1, 2, 3 stayed under their quotas" \
  "$work/one.json" "$work/waiting-enough.json"
results "$work/one-waiting.json" 3 600 0.9 3 server.copies.1.throttling.throttled_periods=10
verdict "one of three waiting" 1 "copy 2 stayed under its quota" \
  "$work/one.json" "$work/one-waiting.json"
results "$work/saturated.json" 3 400 0.05 3.8
verdict "three under quota on a saturated runner" 3 "inconclusive: the runner, not the server, limited the run" \
  "$work/one.json" "$work/saturated.json"
# A fail outweighs a limit of the runner.
results "$work/saturated-failed.json" 3 400 0.05 3.8 check_ins.failed=1
verdict "a fail on a saturated runner" 1 "1 check-ins got an answer other than 200 or 503" \
  "$work/one.json" "$work/saturated-failed.json"

# Results it cannot judge.
results "$work/uncapped.json" 3 600 0.9 3 'server.copies.0.throttling=null'
verdict "a copy with no quota" 1 "copy 1 has no throttling" "$work/one.json" "$work/uncapped.json"
results "$work/no-cpu.json" 3 600 0.9 3 'cpu=null'
verdict "no machine CPU" 1 "no cpu.busy_cores" "$work/one.json" "$work/no-cpu.json"
results "$work/sqlite.json" 1 300 0.9 1.5 'servers.database="sqlite"'
verdict "SQLite" 1 "did not run on PostgreSQL" "$work/sqlite.json" "$work/three.json"
verdict "the files swapped" 1 "ran 3 copies, not one" "$work/three.json" "$work/one.json"
verdict "no file" 1 "No such file" "$work/one.json" "$work/none.json"
status=0
"$gate" "$work/one.json" >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with one results file it exited $status, not 2"

workflow=.github/workflows/release.yml
grep -qF 'server/iof-load/scenarios/capacity.toml' "$workflow" || fail "$workflow does not run the capacity scenario"
grep -Eq 'scripts/load\.sh --cpu-quota 15% --uid ' "$workflow" || fail "$workflow does not cap each copy's CPU"
grep -qF 'for copies in 1 3; do' "$workflow" || fail "$workflow does not run it on one copy and on three"
# shellcheck disable=SC2016 # the workflow's own text, not expanded here
grep -qF '"$RUNNER_TEMP/capacity-$copies.json"' "$workflow" || fail "$workflow does not keep each run's results"
# shellcheck disable=SC2016
grep -qF '/iof_capacity_$copies" "$copies"' "$workflow" || fail "$workflow does not run each on its own copies and database"
grep -Eq 'scripts/capacity-gate\.py .*capacity-1\.json.*capacity-3\.json' "$workflow" ||
  fail "$workflow does not run the gate on the two"
echo "capacity-gate: three copies must answer 1.5 times one, the copies' throttling says whether the run measured them, and the release runs it"
