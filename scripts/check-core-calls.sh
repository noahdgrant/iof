#!/usr/bin/env bash
# Fails when the calls into the agent core that agent/core/include/iof/core.h declares
# differ from the "Agent core and transport" table of the protocol design: each
# iof_core_ function must be in both, with the same number of parameters. A header or
# design that names no call fails, so that it never passes unchecked. The header must
# cite the design by its folder and name, design/protocol.md.
# Usage: check-core-calls.sh [header] [design]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
python3 - "${1:-agent/core/include/iof/core.h}" "${2:-design/protocol.md}" <<'PY'
import pathlib, re, sys

header, design = pathlib.Path(sys.argv[1]), sys.argv[2]

def arity(params):
    params = params.strip()
    return 0 if params in ('', 'void') else params.count(',') + 1

declared = {name: arity(params) for name, params in
            re.findall(r'^\w[\w\s\*]*\b(iof_core_\w+)\(([^)]*)\);', header.read_text(), re.M)}
if not pathlib.Path(design).is_file():
    sys.exit(f'{design}: no protocol design')
section = pathlib.Path(design).read_text().split('#### Agent core and transport', 1)
table = section[1].split('\n#', 1)[0] if len(section) == 2 else ''
designed = {name: arity(params) for name, params in
            re.findall(r'^\| `(iof_core_\w+)\(([^)]*)\)`', table, re.M)}
if not declared or not designed:
    sys.exit(f'{header} or {design} names no iof_core_ call')
cite = '/'.join(pathlib.Path(design).parts[-2:])
problems = [] if cite in header.read_text() else [f'{header} does not cite {cite}']
problems += [f'{design} has no {n}, which {header} declares' for n in sorted(declared.keys() - designed.keys())]
problems += [f'{header} does not declare {n}, which {design} lists' for n in sorted(designed.keys() - declared.keys())]
problems += [f'{n} takes {declared[n]} parameters in {header} but {designed[n]} in {design}'
             for n in sorted(declared.keys() & designed.keys()) if declared[n] != designed[n]]
if problems:
    sys.exit('\n'.join(problems))
print(f'core calls agree with {design}: {len(declared)} calls')
PY
