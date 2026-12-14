#!/usr/bin/env python3
"""Checks that no platform builds a file out of another platform's folder.

Usage: check-platform-folders.py [repository]

A platform's folders are agent/ports/<platform>/ and samples/<platform>/. What more than one
platform builds is in a folder of agent/ports/ that belongs to none, whose tests the core part
runs: a folder of agent/ports/ is such a shared one when a pattern of the core part matches it
(scripts/checks/core/paths), so no list of platforms is kept. The core and the shared folders
build on no platform's folder either.

It reads the build files and each #include of these folders, and fails naming each line that
names the folder of another platform, as ports/<name>/, samples/<name>/ or ../<name>/. It
cannot tell a path a build puts together from parts. A README or a comment may name any
folder. Exits 0 when there is none, 1 when there is one, and 2 when it cannot read the lists.
"""
import os
import re
import subprocess
import sys

BUILD_FILE = re.compile(r'(^|/)(CMakeLists\.txt|Kconfig|Cargo\.toml|idf_component\.yml|[^/]+\.cmake)$')
SOURCE = re.compile(r'\.(c|h|cpp|rs|S|ld)$')
INCLUDE = re.compile(r'\s*(#\s*include\b|#\[path\b|INCLUDE\b)|.*\binclude(_str|_bytes)?!')
OWN = re.compile(r'(agent/ports|samples)/([^/]+)/')
# Looked ahead for, as one name can follow another: ../ports/one.
NAMED = re.compile(r'(?<![A-Za-z0-9_-])(?=(\.\.|ports|samples)/([A-Za-z0-9_-]+)(?![A-Za-z0-9_.-]))')


def shared_ports(root, names):
    """Those of the folders of agent/ports/ the core part reads."""
    paths = {f'agent/ports/{name}/CMakeLists.txt': name for name in names}
    found = subprocess.run([os.path.join(root, 'scripts/changed-parts.sh'), '--readers'], cwd=root,
                           input=b''.join(os.fsencode(p) + b'\0' for p in paths), capture_output=True)
    if found.returncode != 0:
        sys.stderr.write(os.fsdecode(found.stderr))
        raise SystemExit(2)
    entries = [e.split('\t', 1) for e in os.fsdecode(found.stdout).split('\0')[:-1]]
    return {paths[path] for owner, path in entries if owner == 'core'}


def main(root):
    listed = subprocess.run(
        ['git', '-C', root, 'ls-files', '-z', '--cached', '--others', '--exclude-standard'],
        check=True, capture_output=True).stdout
    files = [f for f in os.fsdecode(listed).split('\0') if f and os.path.isfile(os.path.join(root, f))]
    folders = {'ports': set(), 'samples': set()}
    for file in files:
        own = OWN.match(file)
        if own:
            folders[os.path.basename(own.group(1))].add(own.group(2))
    shared = shared_ports(root, folders['ports'])
    if not shared:
        print('check-platform-folders: the core part reads no folder of agent/ports/', file=sys.stderr)
        return 2
    messages = []
    for file in files:
        own = OWN.match(file)
        if not own and not file.startswith(('agent/core/', 'agent/test-support/')):
            continue
        build = BUILD_FILE.search(file)
        if not build and not SOURCE.search(file):
            continue
        kind, name = (os.path.basename(own.group(1)), own.group(2)) if own else ('ports', '')
        # None for what no platform owns, which may name no platform's folder.
        platform = None if not own or (kind == 'ports' and name in shared) else name
        with open(os.path.join(root, file), errors='replace') as lines:
            for number, line in enumerate(lines, 1):
                if build and line.lstrip().startswith('#') or not build and not INCLUDE.match(line):
                    continue
                for named in NAMED.finditer(line):
                    where = kind if named.group(1) == '..' else named.group(1)
                    other = named.group(2)
                    if other not in folders[where] or other == platform:
                        continue
                    if where == 'ports' and other in shared:
                        continue
                    folder = f'agent/ports/{other}/' if where == 'ports' else f'samples/{other}/'
                    messages.append(
                        f"{file}:{number}: {'builds on' if platform else 'no platform owns it, and it builds on'} "
                        f'{folder}, the folder of another platform; move what they share to a folder of its own '
                        f'under agent/ports/, whose tests the core part runs (scripts/checks/core/paths)')
    if messages:
        print('\n'.join(dict.fromkeys(messages)), file=sys.stderr)
        return 1
    print(f"check-platform-folders: no platform builds on another's folder ({', '.join(sorted(shared))} are shared)")
    return 0


if __name__ == '__main__':
    sys.exit(main(os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else '.')))
