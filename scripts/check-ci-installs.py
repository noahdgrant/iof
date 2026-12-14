#!/usr/bin/env python3
"""Checks that a download cannot hang a CI job, nor a change request push out main's caches.

Usage: check-ci-installs.py [repository]

Fails when a workflow, a script or a Dockerfile runs apt itself instead of
scripts/apt-install.sh, which gives up on a stalled mirror and retries, or when a workflow
step that installs has no timeout-minutes of its own below its job's. Fails too when a step
of a workflow or of an action in .github/actions saves a cache on a change request: no other
change request can read it, and it takes the place of main's, which they all read. So
actions/cache/save is for a push alone, and actions/cache, which always saves, only for the
small tools in SMALL_TOOLS. The one exception is the records of the checks' passes
(PASSES), a few kilobytes by which a change request does not run a part again. What the setup actions cache themselves, such as setup-python's
pip cache, is not looked at. Comment lines and documents are not read. Exits 0 when all hold and 1 otherwise, naming each line.
"""
import pathlib
import re
import subprocess
import sys

APT = re.compile(r'\b(apt-get|aptitude)\b|\bapt\s+(-\S+\s+)*(install|update|upgrade|full-upgrade|build-dep)\b')
INSTALLS = re.compile(r'\b(apt-install\.sh|fetch-arm-toolchain\.sh|fetch-zephyr-sdk\.sh)\b')
# The script that runs apt, and this check and the tests, which name its commands.
EXEMPT = {'scripts/apt-install.sh', 'scripts/test-apt-install.sh',
          'scripts/check-ci-installs.py', 'scripts/test-check-ci-installs.sh'}

# How the key starts of each cache actions/cache may keep, a pinned tool that seldom changes.
SMALL_TOOLS = ('arm-gnu-toolchain-', 'cargo-deny-', 'cddl-')


# The start of the key and the one path of the cache a change request may save
# (scripts/ci-passes.py).
PASSES = ('check-passes-', 'build/check-passes/kept/passes.tsv')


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


def unguarded_saves(path, lines):
    # An action's steps are two levels further out than a workflow's.
    indent = '    ' if path.startswith('.github/actions/') else '      '
    keys = indent + '  '
    for step in blocks([line for line in lines if not line.lstrip().startswith('#')], rf'{indent}- '):
        step = [keys + step[0][len(keys):], *step[1:]]

        def value(key, inside=keys):
            return next((m[1] for line in step if (m := re.match(rf'{inside}{key}:\s*(.+)', line))), '')

        uses, name = value('uses').strip('\'"'), value('name') or '?'
        if uses.startswith('actions/cache@') and not value('key', keys + '  ').startswith(SMALL_TOOLS):
            yield (f"{path}: step '{name}' uses actions/cache, which saves on a change request too; "
                   'use actions/cache/restore, and actions/cache/save on a push')
        if not uses.startswith('actions/cache/save@'):
            continue
        if value('key', keys + '  ').startswith(PASSES[0]) and value('path', keys + '  ') == PASSES[1]:
            continue
        condition = value('if')
        if not re.match(r"github\.event_name == 'push'( && |$)", condition) or '||' in condition:
            yield f"{path}: step '{name}' saves a cache on more than a push; start its if with github.event_name == 'push' &&"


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
        if path.startswith(('.github/workflows/', '.github/actions/')):
            failures.extend(unguarded_saves(path, lines))
    if failures:
        print('\n'.join(failures), file=sys.stderr)
        return 1
    print('check-ci-installs: every install gives up on a stall, and only a push saves a large cache')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else '.'))
