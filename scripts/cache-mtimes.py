#!/usr/bin/env python3
"""Keeps cached builds of this repository usable in a fresh checkout.

Usage: cache-mtimes.py save|restore <record>

cargo and ninja rebuild what is older than its source, and a checkout writes every file
anew, so a restored build would be built again in full. `save` records each tracked file's
content (its git blob) and modification time. `restore` gives a file whose content is still
that recorded its time back, and leaves every other file as it is, so what changed is newer
than the build and is built again. A record that is not there restores nothing. Run it from
the repository's root. Exits 0, or 2 on a wrong usage.
"""
import json
import os
import pathlib
import subprocess
import sys


def tracked():
    """Each tracked file that is no symlink or submodule, with its blob."""
    listed = subprocess.run(['git', 'ls-files', '-s', '-z'], check=True, capture_output=True).stdout
    for entry in filter(None, os.fsdecode(listed).split('\0')):
        about, path = entry.split('\t', 1)
        mode, blob, _ = about.split()
        if mode.startswith('100'):
            yield path, blob


def main(command, record):
    record = pathlib.Path(record)
    if command == 'save':
        record.parent.mkdir(parents=True, exist_ok=True)
        record.write_text(json.dumps({path: [blob, os.stat(path).st_mtime_ns]
                                      for path, blob in tracked() if os.path.isfile(path)}))
    elif record.is_file():
        saved = json.loads(record.read_text())
        for path, blob in tracked():
            if path in saved and saved[path][0] == blob and os.path.isfile(path):
                os.utime(path, ns=(saved[path][1], saved[path][1]))


if __name__ == '__main__':
    if len(sys.argv) != 3 or sys.argv[1] not in ('save', 'restore'):
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    main(*sys.argv[1:])
