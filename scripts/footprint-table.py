#!/usr/bin/env python3
"""Prints the release notes' section of the agent's costs from the rows scripts/footprint.sh
prints: its flash and RAM (IOF-288), the time to check a signature (IOF-289) and its flash
writes a day (IOF-290), on every platform. A platform with a figure missing, or a row it
does not know, fails it, naming each, so a release never publishes a table with a gap.

Usage: scripts/footprint-table.py <commit> <rows file>...
"""
import sys

# The platforms the agent supports, in the table's order.
PLATFORMS = {
    "zephyr": "Zephyr",
    "nuttx": "NuttX",
    "freertos": "FreeRTOS",
    "threadx": "ThreadX",
    "esp-idf": "ESP-IDF",
    "baremetal": "Bare metal",
    "linux": "Linux",
}
# The columns of each kind of row, the kind and the platform included.
COLUMNS = {"build": 3, "size": 5, "verify": 4, "writes": 5}
SLOTS = ("1024", "4096")
PIECE = 256
RECORD = 13

USAGE = "usage: scripts/footprint-table.py <commit> <rows file>..."


def read(paths):
    """The rows, by kind and platform (and slot for a size), and what is wrong with them."""
    rows, wrong = {}, []
    for path in paths:
        with open(path, encoding="utf-8") as file:
            for line in file.read().splitlines():
                if not line:
                    continue
                cells = line.split("\t")
                kind = cells[0]
                if COLUMNS.get(kind) != len(cells) or cells[1] not in PLATFORMS or not all(cells):
                    wrong.append(f"not a row: {line!r}")
                    continue
                numbers = {"size": cells[2:5], "verify": cells[2:3], "writes": cells[2:4]}
                if not all(n.isascii() and n.isdigit() for n in numbers.get(kind, [])):
                    wrong.append(f"not a number in: {line!r}")
                    continue
                key = (kind, cells[1], cells[2]) if kind == "size" else (kind, cells[1])
                if key in rows:
                    wrong.append(f"a second row for {' '.join(key)}")
                rows[key] = cells[2:]
    for platform in PLATFORMS:
        for key in [("build", platform), ("verify", platform), ("writes", platform)] + [
            ("size", platform, slot) for slot in SLOTS
        ]:
            if key not in rows:
                wrong.append(f"no row for {' '.join(key)}")
    return rows, wrong


def table(commit, rows):
    def storage(slot):
        return 2 * (slot + -(-slot // PIECE) * RECORD)

    out = [
        "## Agent costs",
        "",
        f"What the agent costs on each platform, measured at {commit} by `scripts/footprint.sh`.",
        "",
        "### Flash and RAM",
        "",
        "What the agent adds to a firmware: an application in `tests/footprint` built with the",
        "agent and without it, and the difference, with the core and the platform layer and no",
        "transport. The slot sizes are examples, not defaults, and each build sets the receive",
        "buffer to the slot size. Flag set storage is flash besides: two slots, each held in",
        f"pieces of {PIECE} bytes with {RECORD} bytes of record per piece.",
        "",
        "| Platform | Slot size (example) | Flash | RAM | Flag set storage (flash) | Build |",
        "|---|---|---|---|---|---|",
    ]
    for platform, name in PLATFORMS.items():
        build = rows[("build", platform)][0]
        for slot in SLOTS:
            _, flash, ram = rows[("size", platform, slot)]
            out.append(
                f"| {name} | {slot} bytes | {flash} bytes | {ram} bytes "
                f"| {storage(int(slot))} bytes | {build} |"
            )
    out += [
        "",
        "### Signature check",
        "",
        "The time to check one flag set's signature (ECDSA P-256 over SHA-256 of 1024 bytes). An",
        "emulator counts instructions, not a chip's cycles, and this computer is no device: these",
        "show how the figure moves between releases, and a board measures what a device takes.",
        "",
        "| Platform | Time | Board or emulator |",
        "|---|---|---|",
    ]
    for platform, name in PLATFORMS.items():
        us, where = rows[("verify", platform)]
        out.append(f"| {name} | {int(us) / 1000:.1f} ms | {where} |")
    out += [
        "",
        "### Flash writes per day",
        "",
        "The records the agent writes or deletes in its store in one day, counted by running the",
        "agent core, the same on every platform, on a computer through the schedule named. What",
        "one record costs the flash depends on the platform's store.",
        "",
        "| Platform | Without a change | With a change | Schedule |",
        "|---|---|---|---|",
    ]
    for platform, name in PLATFORMS.items():
        without, change, schedule = rows[("writes", platform)]
        out.append(f"| {name} | {without} | {change} | {schedule} |")
    return "\n".join(out)


def main(argv):
    if len(argv) < 2:
        print(USAGE, file=sys.stderr)
        return 2
    try:
        rows, wrong = read(argv[1:])
    except OSError as error:
        print(f"footprint-table: {error}", file=sys.stderr)
        return 1
    if wrong:
        for problem in wrong:
            print(f"footprint-table: {problem}", file=sys.stderr)
        return 1
    print(table(argv[0], rows))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
