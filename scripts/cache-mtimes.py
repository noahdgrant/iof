#!/usr/bin/env python3
"""Keeps cached builds of this repository usable in a fresh checkout.

Usage: cache-mtimes.py save <record>
       cache-mtimes.py restore <record>...

cargo and ninja rebuild what is older than its source, and a checkout writes every file
anew, so a restored build would be built again in full. `save` records each tracked file's
content (its git blob) and modification time. `restore` gives a file whose content is still
that recorded its time back, and leaves every other file as it is, so what changed is newer
than the build and is built again. With builds from several caches, each with a record of its
own, a file gets its time back only when its content is what every record has: one that any
of the builds has not seen stays new. A record that is not there is of a cache that was not
restored, and is left out; with none, nothing changes. Run it from the repository's root.
Exits 0, or 2 on a wrong usage.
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


def main(command, *records):
    if command == 'save':
        record = pathlib.Path(records[0])
        record.parent.mkdir(parents=True, exist_ok=True)
        record.write_text(json.dumps({path: [blob, os.stat(path).st_mtime_ns]
                                      for path, blob in tracked() if os.path.isfile(path)}))
        return
    saved = [json.loads(pathlib.Path(record).read_text()) for record in records if os.path.isfile(record)]
    for path, blob in tracked():
        if saved and all(path in each and each[path][0] == blob for each in saved) and os.path.isfile(path):
            oldest = min(each[path][1] for each in saved)  # older than each of the builds
            os.utime(path, ns=(oldest, oldest))


if __name__ == '__main__':
    if len(sys.argv) < 3 or sys.argv[1] not in ('save', 'restore') or (sys.argv[1] == 'save' and len(sys.argv) != 3):
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    main(*sys.argv[1:])
