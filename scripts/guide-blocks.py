#!/usr/bin/env python3
"""Writes the ```sh blocks of the guides it is given, in order, as one bash script on stdout.

scripts/test-guides.sh runs the script to follow the guides as their reader would. Each
block is preceded by an `echo "--- <guide>:<line>"`, so a failure names its block. A
marker on its own line, with only blank lines between it and the next ```sh block,
changes how that block runs:

    <!-- guide-test: skip, <why> -->   the block is not run
    <!-- guide-test: background -->    the block runs in the background, and the script
                                       goes on once it prints "iof-server: serving"
    <!-- guide-test: again -->         the block runs twice, for a step a reader repeats
    <!-- guide-test: then <command> --> the block runs, then the command, which checks
                                       what the guide says the reader sees

Any other line, a plain ``` block included, cancels a marker. It fails when a block is
not closed or a guide holds no ```sh block.

Usage: guide-blocks.py <guide>...
"""
import re
import sys

MARKER = re.compile(r'<!-- guide-test: (skip, .+|background|again|then .+) -->')


def blocks(guide, marker, block, start):
    """The script lines for one block of `guide` that starts at line `start`."""
    where = f'{guide}:{start}'
    if marker is None:
        return [f'echo "--- {where}"', *block]
    if marker.startswith('skip'):
        return [f'echo "--- {where}: not run ({marker})"']
    if marker.startswith('then '):
        return [f'echo "--- {where}"', *block, f'echo "--- {where}: then"',
                marker.removeprefix('then ')]
    if marker == 'again':
        return [f'echo "--- {where}"', *block, f'echo "--- {where}: again"', *block]
    return [
        f'echo "--- {where}: in the background"',
        '(', *block, ') >/tmp/background.log 2>&1 &',
        'pid=$!',
        'grep -q -m1 "iof-server: serving" < <(tail -n +1 -f --pid="$pid" /tmp/background.log)'
        f' || {{ cat /tmp/background.log; echo "{where}: the server did not start" >&2; exit 1; }}',
    ]


def script(guide):
    """The script lines for every ```sh block of `guide`."""
    lines, marker, block, fence, start, found = [], None, None, None, 0, 0
    for number, line in enumerate(open(guide).read().split('\n'), 1):
        if block is not None:
            if line == '```':
                if fence == '```sh':
                    lines += blocks(guide, marker, block, start)
                    found += 1
                block, marker = None, None
            else:
                block.append(line)
        elif line.startswith('```'):
            block, fence, start = [], line, number
        elif line.strip():
            matched = MARKER.fullmatch(line.strip())
            marker = matched.group(1) if matched else None
    if block is not None:
        sys.exit(f'{guide}:{start}: the block is not closed')
    if found == 0:
        sys.exit(f'{guide}: holds no ```sh block to run')
    return lines


if len(sys.argv) < 2:
    sys.exit('usage: guide-blocks.py <guide>...')
print('\n'.join(line for guide in sys.argv[1:] for line in script(guide)))
