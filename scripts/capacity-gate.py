#!/usr/bin/env python3
"""The release's capacity gate (IOF-408): reads the load harness's results of the capacity
scenario on one PostgreSQL copy and on three, each copy held to the same CPU quota, and passes
only when three answered at least 1.5 times the check-ins a second of one, and neither answered
any but 200 and 503.

The CPU each copy's cgroup counted says whether the run measured the copies or the runner:

- The one copy must have been throttled in most of its periods, so that what it answered is a
  copy's ceiling.
- The one copy must answer at least half of what each of the three does. Less means it
  collapsed: offered more than it could serve, it spent its CPU on check-ins it refused.
- Three copies under their quota while PostgreSQL and the harness had CPU to spare fail: then
  something other than CPU, such as a turn they share, limits the copies.
- When PostgreSQL and the harness used what the runner had left beside the copies, the run says
  nothing about the server. That is inconclusive, and blocks the release as a fail does.

Exits 0 when it passes, 1 when it fails, 3 when it is inconclusive and 2 on bad usage.

Usage: scripts/capacity-gate.py <one copy's results> <three copies' results>
"""
import json
import sys

USAGE = "usage: scripts/capacity-gate.py <one copy's results> <three copies' results>"
# Three copies answer at least this many times what one does. A turn shared again holds them
# under it, with room for a shared runner's noise.
MARGIN = 1.5
# The one copy collapsed when each of several answers more than this many times what it does.
# It is offered three times as far past its ceiling as they are, and refusing the rest takes
# CPU, so it answers less than each of them, but no less than half.
COLLAPSED = 2
# A copy is held at its quota when it was throttled in more than this share of its periods.
THROTTLED = 0.5
# PostgreSQL and the harness used what the runner had left when they kept this share of the
# CPUs the copies left busy.
SATURATED = 0.9
PASS, FAIL, USAGE_ERROR, INCONCLUSIVE = 0, 1, 2, 3


class Bad(Exception):
    """A results file the gate cannot read a measure from."""


def number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def measure(results, name, path):
    value = results
    for key in path.split("."):
        value = value.get(key) if isinstance(value, dict) else None
    if not number(value):
        raise Bad(f"{name}: no {path}")
    return value


class Run:
    """What the gate reads of one results file."""

    def __init__(self, name, results):
        self.name = name
        self.copies = measure(results, name, "servers.copies")
        if results.get("servers", {}).get("database") != "postgres":
            raise Bad(f"{name}: the copies did not run on PostgreSQL")
        self.per_second = measure(results, name, "check_ins.per_second")
        self.failed = measure(results, name, "check_ins.failed")
        self.refused = measure(results, name, "check_ins.refused")
        self.cpus = measure(results, name, "machine.cpus")
        self.busy = measure(results, name, "cpu.busy_cores")
        copies = results.get("server", {}).get("copies")
        if not isinstance(copies, list) or len(copies) != self.copies:
            raise Bad(f"{name}: server.copies does not match servers.copies")
        self.copy_cores = 0.0
        self.throttled = []
        for index, copy in enumerate(copies):
            self.copy_cores += measure({"copy": copy}, name, "copy.cpu_cores")
            throttling = copy.get("throttling") if isinstance(copy, dict) else None
            if not isinstance(throttling, dict):
                raise Bad(
                    f"{name}: copy {index + 1} has no throttling: run each copy under a CPU "
                    "quota, with scripts/load.sh --cpu-quota"
                )
            periods = measure(throttling, name, "periods")
            throttled = measure(throttling, name, "throttled_periods")
            self.throttled.append(throttled / periods if periods else 0.0)

    def label(self):
        return "one copy" if self.copies == 1 else f"{self.copies} copies"

    def saturated(self):
        """Whether PostgreSQL, the harness and the rest used what the copies left."""
        left = self.cpus - self.copy_cores
        return left <= 0 or self.busy - self.copy_cores >= SATURATED * left

    def spare(self):
        return f"{self.cpus - self.busy:.2f} of {self.cpus} CPUs idle"


def gate(one, three):
    """The verdict and the lines that say why."""
    fails, limited = [], []
    for run in (one, three):
        if run.failed:
            fails.append(
                f"{run.label()}: {run.failed} check-ins got an answer other than 200 or 503, "
                "or none"
            )
    if one.throttled[0] <= THROTTLED:
        line = (
            f"one copy was throttled in {one.throttled[0]:.0%} of its periods, not most, so "
            "what it answered is not a copy's ceiling"
        )
        if one.saturated():
            limited.append(f"{line}: PostgreSQL and the harness used the rest ({one.spare()})")
        else:
            fails.append(f"{line}, and the runner had CPU to spare ({one.spare()})")
    under = [n + 1 for n, share in enumerate(three.throttled) if share <= THROTTLED]
    if under:
        which = ", ".join(map(str, under))
        line = f"{three.label()}: " + (
            f"copy {which} stayed under its quota"
            if len(under) == 1
            else f"copies {which} stayed under their quotas"
        )
        if three.saturated():
            limited.append(f"{line}, while PostgreSQL and the harness used the rest "
                           f"({three.spare()})")
        else:
            fails.append(
                f"{line} while PostgreSQL and the harness were not saturated "
                f"({three.spare()}): something other than CPU limits the copies"
            )
    ratio = three.per_second / one.per_second if one.per_second else float("inf")
    if ratio < MARGIN:
        line = (
            f"{three.label()} answered {three.per_second:.1f} check-ins a second, "
            f"{ratio:.2f} times one copy's {one.per_second:.1f}, under {MARGIN}"
        )
        if three.saturated():
            limited.append(f"{line}, while PostgreSQL and the harness used the rest "
                           f"({three.spare()})")
        else:
            fails.append(line)
    elif ratio > COLLAPSED * three.copies:
        fails.append(
            f"{three.label()} answered {ratio:.2f} times one copy's {one.per_second:.1f} check-ins "
            f"a second, over {COLLAPSED * three.copies:g}: the one copy answered less than a copy "
            f"can, and refused {one.refused}"
        )
    summary = (
        f"one copy answered {one.per_second:.1f} check-ins a second and {three.label()} "
        f"{three.per_second:.1f}, {ratio:.2f} times as many; {one.refused} and "
        f"{three.refused} were refused with 503"
    )
    if fails:
        return FAIL, fails + [summary]
    if limited:
        return INCONCLUSIVE, limited + [
            summary,
            "inconclusive: the runner, not the server, limited the run",
        ]
    return PASS, [summary]


def main(args):
    if len(args) != 2:
        print(USAGE, file=sys.stderr)
        return USAGE_ERROR
    runs = []
    try:
        for name in args:
            try:
                with open(name, encoding="utf-8") as file:
                    results = json.load(file)
            except (OSError, ValueError) as error:
                raise Bad(f"{name}: {error}") from error
            runs.append(Run(name, results))
        one, three = runs
        if one.copies != 1:
            raise Bad(f"{one.name}: ran {one.copies} copies, not one")
        if three.copies < 2:
            raise Bad(f"{three.name}: ran {three.copies} copy, not several")
    except Bad as error:
        print(f"capacity-gate: {error}", file=sys.stderr)
        return FAIL
    verdict, lines = gate(one, three)
    out = sys.stdout if verdict == PASS else sys.stderr
    for line in lines:
        print(f"capacity-gate: {line}", file=out)
    return verdict


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
