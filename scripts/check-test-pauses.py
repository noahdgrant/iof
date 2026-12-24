#!/usr/bin/env python3
"""Checks that a test waits for what happens, and not for time (AGENTS.md, "Rules").

Usage: check-test-pauses.py [repository]

Fails on a pause in a test, such as a sleep, with no reason beside it: a comment on its line
or right above it that says `pause: <why only time will do>`. Tests are the files under a
tests/ or src/test/ folder, scripts/test-*.sh and scripts/end-to-end-lib.sh, the server's
test support, and what follows `#[cfg(test)]` before a module in a Rust file. A Rust test
whose clock is paused (`start_paused`) waits for no time, so it needs no reason, and neither
does a `sleep` a script runs in the background, as a process that lasts. Exits 0 when all
hold and 1 otherwise, naming each line.
"""
import pathlib
import re
import subprocess
import sys

PAUSES = {
    '.rs': re.compile(r'\bsleep(_until)?\('),
    '.py': re.compile(r'\b(time|asyncio)\.sleep\(|\bwait_for_timeout\(|\bsetTimeout\('),
    '.sh': re.compile(r'(^|[;&|(]|\b(do|then|else))\s*sleep\s+[^\s&;]+(?!\s*&)\s*($|[;)}|#]|&&)|\btime\.sleep\('),
    '.java': re.compile(r'\bThread\.sleep\('),
    '.kt': re.compile(r'\b(Thread\.sleep|delay)\('),
    '.ts': re.compile(r'\bsetTimeout\(|\bwaitForTimeout\('),
}
PAUSES['.tsx'] = PAUSES['.ts']
TEST_FILE = re.compile(
    r'(^|/)tests/|(^|/)src/test/|^scripts/(test-[^/]*|end-to-end-lib)\.sh$|^server/iof-server-test-support/|\.test\.tsx?$')
# The check's own test, which writes such lines.
EXEMPT = {'scripts/test-check-test-pauses.sh'}
COMMENT = re.compile(r'\s*(//|#|\*)')
REASON = re.compile(r'(//|#|\*).*\bpause: \S')


def tested(path, lines):
    """The number of the first line that is a test's, or None."""
    if TEST_FILE.search(path):
        return 0
    if path.endswith('.rs'):
        for number, line in enumerate(lines[:-1]):
            if line.strip() == '#[cfg(test)]' and re.match(r'\s*mod \w+ \{', lines[number + 1]):
                return number
    return None


def has_reason(lines, number):
    if REASON.search(lines[number]):
        return True
    above = number - 1
    while above >= 0 and COMMENT.match(lines[above]):
        if REASON.search(lines[above]):
            return True
        above -= 1
    return False


def unexplained(path, text):
    pause = PAUSES[pathlib.PurePath(path).suffix]
    lines = text.splitlines()
    first = tested(path, lines)
    if first is None:
        return
    paused_clock = False
    for number, line in enumerate(lines[first:], first):
        if re.match(r'\s*#\[(tokio::)?test\b', line):
            paused_clock = 'start_paused = true' in line
        if COMMENT.match(line) or paused_clock or not pause.search(line):
            continue
        if not has_reason(lines, number):
            yield (f'{path}:{number + 1}: a pause with no reason: wait for the event it is there for, or say '
                   f'"pause: <why only time will do>" in a comment above it: {line.strip()}')


def main(repository):
    listed = subprocess.run(
        ['git', '-C', repository, 'ls-files', '-z', '--cached', '--others', '--exclude-standard'],
        check=True, capture_output=True, text=True).stdout.split('\0')
    found = []
    for path in listed:
        file = pathlib.Path(repository, path)
        if path not in EXEMPT and pathlib.PurePath(path).suffix in PAUSES and file.is_file():
            found += unexplained(path, file.read_text(errors='replace'))
    for line in found:
        print(f'check-test-pauses: {line}', file=sys.stderr)
    return 1 if found else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else '.'))
