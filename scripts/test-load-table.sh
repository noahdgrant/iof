#!/usr/bin/env bash
# Tests scripts/load-table.py, which makes the release notes' section of the load harness's
# results (IOF-249, IOF-250): a row for each results file with every measure, the fleet and
# the machine it ran on, and a measure missing fails it. It also checks that the release
# workflow runs the release scenario on SQLite and on several copies on PostgreSQL, and adds
# the section to the notes beside the agent's costs with scripts/release-notes-section.sh.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-load-table: $1" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
table=scripts/load-table.py

# results <file> <database> <copies>: a results file as iof-load writes it.
results() {
  python3 - "$@" <<'EOF'
import json, sys
path, database, copies = sys.argv[1], sys.argv[2], int(sys.argv[3])
json.dump({
    "scenario": {
        "name": "release", "devices": 10000, "flags": 20, "interval_seconds": 30,
        "changing_share": 0.1, "reconnecting_share": 0.05, "gap_seconds": 60,
        "disable_after_seconds": 60, "duration_seconds": 180, "overload": False,
    },
    "servers": {"copies": copies, "database": database},
    "machine": {"cpus": 4, "cpu_model": "Test CPU", "memory_bytes": 17179869184},
    "check_ins": {
        "count": 60000, "failed": 0, "refused": 0, "late": 2, "per_second": 333.3,
        "latency_ms": {"median": 1.25, "p99": 8.5, "p99_9": 20.75},
    },
    "disable": {"seconds": 31.5, "devices": 10000},
    "server": {
        "copies": [{"cpu_seconds": 90.0, "cpu_cores": 0.5, "peak_memory_bytes": 52428800}] * copies,
        "database_bytes": 104857600,
    },
}, open(path, "w"))
EOF
}
results "$work/sqlite.json" sqlite 1
results "$work/postgres.json" postgres 3

got="$("$table" abc123 "$work/sqlite.json" "$work/postgres.json")"
[ "$(head -n 1 <<<"$got")" = "## Server load" ] || fail "the section's heading is not first: $got"
for line in "measured at abc123 by" \
  "| SQLite, 1 copy | 333.3 | 2 | 1.2 ms | 8.5 ms | 20.8 ms | 31.5 s | 0.50 | 50.0 MiB | 100.0 MiB |" \
  "| PostgreSQL, 3 copies | 333.3 | 2 | 1.2 ms | 8.5 ms | 20.8 ms | 31.5 s | 1.50 | 150.0 MiB | 100.0 MiB |" \
  "not the most the servers can take" \
  "10000 devices with 20 flags, each checking in every 30 s for 180 s" \
  "10% of them have a flag turned on" \
  "5% reconnect after a gap of 60 s" \
  "a flag is disabled 60 s in" \
  "4 CPUs (Test CPU) and 16.0 GiB of memory"; do
  grep -qF -- "$line" <<<"$got" || fail "the section has no \"$line\":
$got"
done

# fails <case> <message> <file>...
fails() {
  local case=$1 message=$2 status=0
  shift 2
  "$table" abc123 "$@" >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = 1 ] && [ ! -s "$work/out" ] || fail "$case: it exited $status and printed $(cat "$work/out")"
  grep -qF -- "$message" "$work/err" || fail "$case: it did not say \"$message\": $(cat "$work/err")"
}
for measure in check_ins.failed check_ins.refused check_ins.late check_ins.per_second check_ins.latency_ms.median check_ins.latency_ms.p99 \
  check_ins.latency_ms.p99_9 disable.seconds server.database_bytes; do
  python3 - "$work/sqlite.json" "$work/missing.json" "$measure" <<'EOF'
import json, sys
results = json.load(open(sys.argv[1]))
*parents, last = sys.argv[3].split(".")
at = results
for key in parents:
    at = at[key]
at[last] = None
json.dump(results, open(sys.argv[2], "w"))
EOF
  fails "no $measure" "no $measure" "$work/missing.json"
done
python3 - "$work/sqlite.json" "$work/missing.json" <<'EOF'
import json, sys
results = json.load(open(sys.argv[1]))
del results["server"]["copies"][0]["peak_memory_bytes"]
json.dump(results, open(sys.argv[2], "w"))
EOF
fails "no memory" "no server.copies[0].peak_memory_bytes" "$work/missing.json"
python3 - "$work/sqlite.json" "$work/missing.json" <<'EOF'
import json, sys
results = json.load(open(sys.argv[1]))
results["check_ins"]["failed"] = 3
json.dump(results, open(sys.argv[2], "w"))
EOF
fails "failed check-ins" "3 check-ins failed" "$work/missing.json"
python3 - "$work/sqlite.json" "$work/missing.json" <<'EOF'
import json, sys
results = json.load(open(sys.argv[1]))
results["check_ins"]["refused"] = 4
json.dump(results, open(sys.argv[2], "w"))
EOF
fails "refused check-ins" "4 check-ins were refused with 503" "$work/missing.json"
fails "no results file" "No such file" "$work/none.json"
status=0
"$table" abc123 >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "with no results file named it exited $status, not 2"

# The section goes into the notes after the agent's costs, and replaces an earlier one.
printf '## What changed\n\n- a fix\n\n## Agent costs\n\nthe costs\n' >"$work/notes.md"
printf '%s\n' "$got" >"$work/section.md"
scripts/release-notes-section.sh "$work/notes.md" "$work/section.md" >"$work/once.md"
scripts/release-notes-section.sh "$work/once.md" "$work/section.md" >"$work/twice.md"
cmp -s "$work/once.md" "$work/twice.md" || fail "adding the section again changed the notes"
[ "$(grep -c '^## ' "$work/twice.md")" = 3 ] || fail "the notes do not hold three sections: $(cat "$work/twice.md")"
[ "$(grep '^## ' "$work/twice.md" | tail -n 1)" = "## Server load" ] ||
  fail "the load section is not after the agent's costs"

workflow=.github/workflows/release.yml
grep -qF 'scripts/load.sh' "$workflow" || fail "$workflow does not run the harness"
grep -qF 'server/iof-load/scenarios/release.toml' "$workflow" || fail "$workflow does not run the release scenario"
grep -Eq 'scripts/load\.sh .*sqlite' "$workflow" || fail "$workflow does not run it on SQLite"
grep -Eq 'scripts/load\.sh .*postgres' "$workflow" || fail "$workflow does not run it on PostgreSQL"
grep -qF 'scripts/load-table.py' "$workflow" || fail "$workflow does not make the section"
grep -Eq 'release-notes-section\.sh .*load' "$workflow" || fail "$workflow does not add the section to the notes"
echo "load-table: every measure is in the section, a missing one fails it, and the release adds it"
