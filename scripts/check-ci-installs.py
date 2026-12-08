#!/usr/bin/env python3
"""Checks that a stalled download cannot hang a CI job until it is cancelled.

Usage: check-ci-installs.py [repository]

Fails when a workflow, a script or a Dockerfile runs apt itself instead of
scripts/apt-install.sh, which gives up on a stalled mirror and retries, or when a workflow
step that installs has no timeout-minutes of its own below its job's. Comment lines and
documents are not read. Exits 0 when all hold and 1 otherwise, naming each line.
"""
import pathlib
import re
import subprocess
import sys

APT = re.compile(r'\b(apt-get|aptitude)\b|\bapt\s+(-\S+\s+)*(install|update|upgrade|full-upgrade|build-dep)\b')
INSTALLS = re.compile(r'\b(apt-install\.sh|fetch-arm-toolchain\.sh)\b')
# The script that runs apt, and this check and the tests, which name its commands.
EXEMPT = {'scripts/apt-install.sh', 'scripts/test-apt-install.sh',
          'scripts/check-ci-installs.py', 'scripts/test-check-ci-installs.sh'}


def runs_commands(path):
    return (path.startswith(('.github/', 'scripts/')) and not path.endswith('.md')
            or path.endswith('.sh') or 'Dockerfile' in pathlib.PurePath(path).name)


def minutes(lines, indent):
    for line in lines:
        found = re.match(rf'{indent}timeout-minutes:\s*(\d+)', line)
        if found:
            return int(found[1])
    return None


def blocks(lines, start):
    """The runs of lines that each begin with a line matching start."""
    found = []
    for line in lines:
        if re.match(start, line):
            found.append([])
        if found:
            found[-1].append(line)
    return found


def unbounded_steps(path, lines):
    code = [line for line in lines if not line.lstrip().startswith('#')]
    for job in blocks(code, r'  [\w-]+:\s*$'):
        job_limit = minutes(job, '    ')
        for step in blocks(job, r'      - '):
            # The step's first key shares its line with the dash.
            step = ['        ' + step[0][8:], *step[1:]]
            run = next((i for i, line in enumerate(step) if line.startswith('        run:')), len(step))
            if not any(INSTALLS.search(line) for line in step[run:]):
                continue
            name = next((m[1] for line in step if (m := re.match(r'        name:\s*(.+)', line))), '?')
            limit = minutes(step, '        ')
            if limit is None:
                yield f"{path}: step '{name}' installs with no timeout-minutes"
            elif job_limit is None:
                yield f"{path}: step '{name}' installs and its job has no timeout-minutes"
            elif limit >= job_limit:
                yield f"{path}: step '{name}' has {limit} minutes, not fewer than its job's {job_limit}"


def main(root):
    root = pathlib.Path(root)
    listed = subprocess.run(['git', '-C', root, 'ls-files', '-z', '--cached', '--others', '--exclude-standard'],
                            check=True, capture_output=True, text=True).stdout
    failures = []
    for path in sorted(filter(None, listed.split('\0'))):
        file = root / path
        if path in EXEMPT or not runs_commands(path) or file.is_symlink() or not file.is_file():
            continue
        lines = file.read_text(errors='replace').splitlines()
        for number, line in enumerate(lines, 1):
            if not line.lstrip().startswith('#') and APT.search(line):
                failures.append(f'{path}:{number}: runs apt itself; use scripts/apt-install.sh')
        if path.startswith('.github/workflows/'):
            failures.extend(unbounded_steps(path, lines))
    if failures:
        print('\n'.join(failures), file=sys.stderr)
        return 1
    print('check-ci-installs: every install gives up on a stall')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else '.'))
