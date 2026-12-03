#!/usr/bin/env bash
# Fails when the calls into the agent core that agent/core/include/iof/core.h declares
# differ from the "Agent core and transport" table of the newest protocol design: each
# iof_core_ function must be in both, with the same number of parameters. A header or
# design directory that names no call fails, so that it never passes unchecked. Every
# "protocol vX" the header cites must be that newest design, and it must cite one.
# Usage: check-core-calls.sh [header] [design directory]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
python3 - "${1:-agent/core/include/iof/core.h}" "${2:-design/protocol}" <<'PY'
import pathlib, re, sys

header, designs = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])

def arity(params):
    params = params.strip()
    return 0 if params in ('', 'void') else params.count(',') + 1

def version(path):
    return [int(n) for n in re.findall(r'\d+', path.stem)]

declared = {name: arity(params) for name, params in
            re.findall(r'^\w[\w\s\*]*\b(iof_core_\w+)\(([^)]*)\);', header.read_text(), re.M)}
newest = max(designs.glob('v*.md'), key=version, default=None)
if newest is None:
    sys.exit(f'{designs}: no protocol design')
section = newest.read_text().split('#### Agent core and transport', 1)
table = section[1].split('\n#', 1)[0] if len(section) == 2 else ''
designed = {name: arity(params) for name, params in
            re.findall(r'^\| `(iof_core_\w+)\(([^)]*)\)`', table, re.M)}
if not declared or not designed:
    sys.exit(f'{header} or {newest} names no iof_core_ call')
cited = set(re.findall(r'\bprotocol (v[\d.]*\d)\b', header.read_text()))
problems = [f'{header} cites protocol {v}, not {newest.stem}' for v in sorted(cited - {newest.stem})]
if not cited:
    problems.append(f'{header} cites no protocol design')
problems += [f'{newest} has no {n}, which {header} declares' for n in sorted(declared.keys() - designed.keys())]
problems += [f'{header} does not declare {n}, which {newest} lists' for n in sorted(designed.keys() - declared.keys())]
problems += [f'{n} takes {declared[n]} parameters in {header} but {designed[n]} in {newest}'
             for n in sorted(declared.keys() & designed.keys()) if declared[n] != designed[n]]
if problems:
    sys.exit('\n'.join(problems))
print(f'core calls agree with {newest}: {len(declared)} calls')
PY
