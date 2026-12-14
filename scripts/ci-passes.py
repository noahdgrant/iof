#!/usr/bin/env python3
"""Keeps the passes of the checks' parts in CI, so that a pull request does not run a part
again that has passed on the same content.

Usage:
  ci-passes.py keep <part> started|passed
                                 records it in build/check-passes/new.tsv, in a pull request's
                                 job; scripts/check.sh runs it before each part, and after one
                                 that passed and did all its work
  ci-passes.py merge <out> <records>...
                                 writes to out the newest record of each kind in those files; a
                                 file that is not there holds none
  ci-passes.py reuse <records>
                                 reads what scripts/changed-parts.sh --outputs prints and prints
                                 it without the parts that passed, and as `reused` a line for
                                 each of those, which names the run it passed in

The newest record of a part, on its content, image and shard, decides: one that started again and
failed, or was stopped, has not passed, whatever it did before. A record counts for a part when its fingerprint is the part's now: a hash of the mode, the
content and the name of each committed file that can decide the part's result
(scripts/changed-parts.sh --reads). Among those are the part's own directory, its job's
workflow, which names the container's image, the tools and their versions, and what
scripts/checks/shared-paths.txt lists under `all`. What else a job's machine holds is told by
the version of GitHub's runner image: a pass outside a container counts only where this job has
the same one. What neither tells, such as a library apt installs at the version of the day, a
record can hide for as long as it counts, DAYS days. A push to main runs every part.

These always run, as no record is kept of them or none can be told to hold:
- a part that called pass_not_kept (scripts/checks/lib.sh), which check.sh sees to;
- a part with a state script and no state-in-ci file (scripts/checks/lib.sh);
- one a matrix runs, unless each of its shards has passed on this content. IOF_CHECK_SHARD says
  which one a job is, such as 0/5;
- every part on a push, and when a person runs all jobs of a run again (GITHUB_RUN_ATTEMPT);
- every part of a pull request from a fork (HEAD_REPO), whose own code writes its records, so
  that one commit could forge the passes of the next.

The records travel in GitHub's cache, which gives a pull request its own entries and no other
pull request's (.github/actions/check-passes). Main's would seldom match: a part is chosen because
a file it reads is not as it is on main.
"""
import hashlib
import os
import pathlib
import re
import subprocess
import sys
import time

# As long as a pass counts on a machine (pass_days in scripts/check.sh).
DAYS = 7
NEW = pathlib.Path('build/check-passes/new.tsv')
CHECKS = pathlib.Path('scripts/checks')
# part, fingerprint, shard, shards, the machine's image, when in milliseconds, whether it passed
# or only started, and the run.
RECORD = re.compile(r'([\w.-]+)\t([0-9a-f]{64})\t(\d+)\t(\d+)\t([\w.-]+)\t(\d+)\t(passed|started)\t(\d+)')


def fingerprint(part):
    """What decides the part's result in CI, or None when that cannot be told."""
    if (CHECKS / part / 'state').exists() and not (CHECKS / part / 'state-in-ci').exists():
        return None
    reads = subprocess.run(['scripts/changed-parts.sh', '--reads', part], capture_output=True)
    tree = subprocess.run(['git', 'ls-tree', '-r', '-z', 'HEAD'], capture_output=True)
    if reads.returncode != 0 or tree.returncode != 0:
        return None
    read = set(reads.stdout.split(b'\0')[:-1])
    entries = [entry for entry in tree.stdout.split(b'\0')[:-1] if entry.split(b'\t', 1)[1] in read]
    return hashlib.sha256(b'\0'.join([part.encode(), *entries])).hexdigest() if entries else None


def image():
    """The image of this machine, or None when it does not say. A container's is named by the
    job's workflow, which the fingerprint holds."""
    if os.path.exists(os.environ.get('IOF_CONTAINER_MARK', '/.dockerenv')):
        return 'container'
    name, version = os.environ.get('ImageOS'), os.environ.get('ImageVersion')
    return f'{name}-{version}' if name and version else None


def records(paths):
    """The newest record of each part, content, shard and image in those files, where it is young
    enough to count. Of two of the same moment, the one that started."""
    oldest, newest = (time.time() - DAYS * 24 * 60 * 60) * 1000, {}
    for path in paths:
        if not os.path.isfile(path):
            continue
        for line in pathlib.Path(path).read_text(errors='replace').splitlines():
            found = RECORD.fullmatch(line)
            if not found or int(found[6]) <= oldest:
                continue
            record = found.groups()
            at = (int(record[5]), record[6] == 'started')
            if record[:5] not in newest or at > newest[record[:5]][0]:
                newest[record[:5]] = at, record
    return [record for _, record in newest.values()]


def keep(part, result):
    if os.environ.get('GITHUB_EVENT_NAME') != 'pull_request':
        return
    hashed, machine = fingerprint(part), image()
    if hashed is None or machine is None:
        if result == 'passed':
            print(f'check: {part}: no record of its pass is kept: what decides it cannot be told')
        return
    shard, shards = os.environ.get('IOF_CHECK_SHARD', '0/1').split('/')
    NEW.parent.mkdir(parents=True, exist_ok=True)
    with NEW.open('a') as new:
        print(part, hashed, shard, shards, machine, time.time_ns() // 10**6, result,
              os.environ['GITHUB_RUN_ID'], sep='\t', file=new)


def merge(out, paths):
    kept = sorted(records(paths))
    pathlib.Path(out).parent.mkdir(parents=True, exist_ok=True)
    pathlib.Path(out).write_text(''.join('\t'.join(r) + '\n' for r in kept))


def passed(part, known):
    """The runs the part passed in with its fingerprint of now, or none."""
    now, machine = fingerprint(part), image()
    runs = {}
    for name, hashed, shard, shards, on, _, result, run in known:
        if result == 'passed' and name == part and hashed == now and on in ('container', machine):
            runs.setdefault(int(shards), {})[int(shard)] = run
    return next((sorted(set(by_shard.values())) for shards, by_shard in runs.items()
                 if shards and set(by_shard) == set(range(shards))), [])


def reuse(path):
    given = dict(line.split('=', 1) for line in sys.stdin.read().splitlines())
    parts, reused = given['parts'].split(), []
    if (os.environ.get('GITHUB_EVENT_NAME') == 'pull_request'
            and os.environ.get('GITHUB_RUN_ATTEMPT') == '1'
            and os.environ.get('HEAD_REPO') == os.environ['GITHUB_REPOSITORY']):
        known = records([path])
        for part in list(parts):
            runs = passed(part, known)
            if runs:
                parts.remove(part)
                reused.append(f"{part}: passed on the same content in run {', '.join(runs)}")
    jobs = dict.fromkeys((CHECKS / part / 'job').read_text().strip() for part in parts)
    print('parts=' + ' '.join(parts))
    print('jobs=' + ' '.join(jobs))
    print('reused<<END_OF_REUSED', *reused, 'END_OF_REUSED', sep='\n')


def main(arguments):
    os.chdir(subprocess.run(['git', 'rev-parse', '--show-toplevel'], check=True,
                            capture_output=True, text=True).stdout.rstrip('\n'))
    match arguments:
        case ['keep', part, ('started' | 'passed') as result]:
            keep(part, result)
        case ['merge', out, *paths]:
            merge(out, paths)
        case ['reuse', path]:
            reuse(path)
        case _:
            sys.exit('usage: scripts/ci-passes.py keep <part> started|passed | merge <out> <records>... | reuse <records>')


if __name__ == '__main__':
    main(sys.argv[1:])
