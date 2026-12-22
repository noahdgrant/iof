#!/usr/bin/env python3
"""Prints the release notes' section of the load harness's results (IOF-249, IOF-250): for each
results file iof-load wrote, the servers it ran against, check-ins per second, check-in latency,
the time from disabling a flag to the last device's set, and the servers' CPU, memory and
database size, with the fleet and the machine. A measure missing, or a check-in that failed or
was refused with 503, fails it, naming each, so a release never publishes a row with a gap.

Usage: scripts/load-table.py <commit> <results file>...
"""
import json
import sys

USAGE = "usage: scripts/load-table.py <commit> <results file>..."
DATABASES = {"sqlite": "SQLite", "postgres": "PostgreSQL"}
# Each measure the row shows, by where the results hold it.
MEASURES = [
    "check_ins.per_second",
    "check_ins.latency_ms.median",
    "check_ins.latency_ms.p99",
    "check_ins.latency_ms.p99_9",
    "disable.seconds",
    "server.database_bytes",
]
COPY_MEASURES = ["cpu_cores", "peak_memory_bytes"]
MIB = 1024 * 1024


def at(results, path):
    """The value at the dotted path, or None."""
    value = results
    for key in path.split("."):
        if not isinstance(value, dict):
            return None
        value = value.get(key)
    return value


def number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def wrong(name, results):
    """What the results file `name` lacks."""
    found = []
    for path in MEASURES:
        if not number(at(results, path)):
            found.append(f"{name}: no {path}")
    copies = at(results, "server.copies")
    if not isinstance(copies, list) or not copies:
        found.append(f"{name}: no server.copies")
        copies = []
    for index, copy in enumerate(copies):
        for measure in COPY_MEASURES:
            if not isinstance(copy, dict) or not number(copy.get(measure)):
                found.append(f"{name}: no server.copies[{index}].{measure}")
    if at(results, "servers.database") not in DATABASES:
        found.append(f"{name}: no servers.database")
    if at(results, "servers.copies") != len(copies):
        found.append(f"{name}: servers.copies does not match server.copies")
    for path in ("check_ins.failed", "check_ins.refused", "check_ins.late"):
        if not number(at(results, path)):
            found.append(f"{name}: no {path}")
    failed = at(results, "check_ins.failed")
    if number(failed) and failed:
        found.append(f"{name}: {failed} check-ins failed")
    refused = at(results, "check_ins.refused")
    if number(refused) and refused:
        found.append(f"{name}: {refused} check-ins were refused with 503")
    for key in ("devices", "flags", "interval_seconds", "changing_share", "reconnecting_share",
                "gap_seconds", "disable_after_seconds", "duration_seconds"):
        if not number(at(results, f"scenario.{key}")):
            found.append(f"{name}: no scenario.{key}")
    for key in ("cpus", "memory_bytes"):
        if not number(at(results, f"machine.{key}")):
            found.append(f"{name}: no machine.{key}")
    return found


def share(value):
    return f"{value * 100:g}%"


def fleet(scenario):
    return (
        f"{scenario['devices']} devices with {scenario['flags']} flags, each checking in every "
        f"{scenario['interval_seconds']} s for {scenario['duration_seconds']} s. When the run "
        f"starts, {share(scenario['changing_share'])} of them have a flag turned on, and "
        f"{share(scenario['reconnecting_share'])} reconnect after a gap of "
        f"{scenario['gap_seconds']} s with a full report; a flag is disabled "
        f"{scenario['disable_after_seconds']} s in."
    )


def machine(results):
    machine = results["machine"]
    model = f" ({machine['cpu_model']})" if machine.get("cpu_model") else ""
    return (
        f"{machine['cpus']} CPUs{model} and {machine['memory_bytes'] / (1024 * MIB):.1f} GiB "
        "of memory"
    )


def section(commit, files):
    out = [
        "## Server load",
        "",
        f"What `iof-server` served, measured at {commit} by the load harness, `iof-load`",
        "(`scripts/load.sh`), with the harness and the servers on one machine. Check-ins per",
        "second is the load the scenario offers, not the most the servers can take. Latency is",
        "the time from when a check-in was due to its whole answer, so one that went late, while",
        "the device's last was unanswered, counts its wait. The time to disable runs from disabling",
        "a flag to the last device's set without it. CPU is the servers' CPU time over the",
        "run, in CPUs, and memory the most each copy held, both added over the copies.",
        "",
        "| Servers | Check-ins per second (offered) | Late | Median | 99th percentile | 99.9th percentile "
        "| Time to disable | CPU | Memory | Database |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    fleets = []
    for results in files:
        copies = results["server"]["copies"]
        count = results["servers"]["copies"]
        latency = results["check_ins"]["latency_ms"]
        cells = [
            f"{DATABASES[results['servers']['database']]}, {count} "
            + ("copy" if count == 1 else "copies"),
            f"{results['check_ins']['per_second']:.1f}",
            f"{results['check_ins']['late']}",
            f"{latency['median']:.1f} ms",
            f"{latency['p99']:.1f} ms",
            f"{latency['p99_9']:.1f} ms",
            f"{results['disable']['seconds']:.1f} s",
            f"{sum(copy['cpu_cores'] for copy in copies):.2f}",
            f"{sum(copy['peak_memory_bytes'] for copy in copies) / MIB:.1f} MiB",
            f"{results['server']['database_bytes'] / MIB:.1f} MiB",
        ]
        out.append("| " + " | ".join(cells) + " |")
        line = f"The fleet: {fleet(results['scenario'])} The machine: {machine(results)}."
        if line not in fleets:
            fleets.append(line)
    out.append("")
    out.extend(fleets)
    return "\n".join(out)


def main(args):
    if len(args) < 2:
        print(USAGE, file=sys.stderr)
        return 2
    commit, names = args[0], args[1:]
    files, found = [], []
    for name in names:
        try:
            with open(name, encoding="utf-8") as file:
                results = json.load(file)
        except (OSError, ValueError) as error:
            found.append(f"{name}: {error}")
            continue
        found.extend(wrong(name, results))
        files.append(results)
    if found:
        for line in found:
            print(f"load-table: {line}", file=sys.stderr)
        return 1
    print(section(commit, files))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
