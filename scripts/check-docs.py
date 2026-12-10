#!/usr/bin/env python3
"""Checks the repository's documents agree: every requirement ID a document under design/
or requirements/ cites is one some requirements/iof/v*.md defines, every relative link
resolves (but one to code from a design version a later version follows), the README links
only approved versions, each row of its platform table links a sample, and no design has
two approved versions. Prints each problem and exits 1, or prints a count and exits 0. scripts/test-check-docs.sh tests it.

Usage: check-docs.py [root]
"""
import os, pathlib, re, runpy, sys

# Check the repository at the directory given, or the current one.
here = pathlib.Path(__file__).resolve().parent
os.chdir(sys.argv[1] if len(sys.argv) > 1 else '.')

# The documents and their links, as scripts/doc-links.py finds them.
doc_links = runpy.run_path(str(here / 'doc-links.py'))
root = pathlib.Path('.')
# An ID is never renumbered or reused, so one any version defines is known.
known = {cited for version in root.glob('requirements/iof/v*.md')
         for cited in re.findall(r'^\| (IOF-\d+) \|', version.read_text(), re.M)}
problems = []

documents = doc_links['documents'](root)


def numbers(path):
    """The numbers in a design version's name, v1.10.md as (1, 10), or None for another file."""
    match = re.fullmatch(r'v(\d+(?:\.\d+)*)', path.stem)
    return tuple(int(n) for n in match.group(1).split('.')) if match else None


def followed(path):
    """Whether path is a version of a design that a later version of it follows."""
    if len(path.parts) != 3 or path.parts[0] != 'design' or numbers(path) is None:
        return False
    return any((numbers(other) or ()) > numbers(path) for other in path.parent.glob('v*.md'))


for path in documents:
    if path.parts[0] in ('design', 'requirements'):
        for cited in sorted(set(re.findall(r'IOF-\d+', path.read_text()))):
            if cited not in known:
                problems.append(f'{path}: cites {cited}, which no requirements version defines')
    for target, linked in doc_links['links'](path):
        # An approved version is frozen, so it can't follow code that moves; the later
        # version names the new place. Its links to other documents must still resolve.
        if linked.exists() or (followed(path) and linked.parts[0] not in ('design', 'requirements')):
            continue
        problems.append(f'{path}: link to {target} does not resolve')

# The README links the approved version of each design and of the requirements.
for target in re.findall(r'\]\(((?:design|requirements)/[^)\s#]+)', (root / 'README.md').read_text()):
    if (root / target).exists() and not re.search(r'^\| Status \| Approved \|$', (root / target).read_text(), re.M):
        problems.append(f'README.md: links {target}, whose Status is not Approved')

# Each platform in the README's table has a sample, samples/<platform>/<transport>, and
# its row links it. The table runs from its header to the next line that is not a row.
table = re.search(r'^\| Platform \| Start here \|\n\|[-|]+\|\n((?:\|.*\n)+)',
                  (root / 'README.md').read_text(), re.M)
if not table:
    problems.append('README.md: no platform table, headed "| Platform | Start here |"')
for row in table.group(1).splitlines() if table else []:
    if not re.search(r'\]\(samples/[^/)#]+/[^/)#]+', row):
        problems.append(f'README.md: the platform table row {row.split("|")[1].strip()} '
                        'links no sample under samples/')

# A design has one approved version, so the one it replaces says it is superseded. These
# add to an earlier version instead of replacing it, which stays approved beside them.
ADDITIONS = {'design/agent/v1.7.md', 'design/ble/v1.2.md', 'design/mqtt/v1.1.md',
             'design/rust/v1.1.md', 'design/rust/v1.2.md', 'design/rust/v1.3.md'}
for folder in sorted(root.glob('design/*')):
    approved = sorted(version.name for version in folder.glob('v*.md')
                      if version.as_posix() not in ADDITIONS
                      and re.search(r'^\| Status \| Approved \|$', version.read_text(), re.M))
    if len(approved) > 1:
        problems.append(f'{folder}: more than one version is Approved: {", ".join(approved)}')

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'documents agree: {len(known)} requirements, {len(documents)} documents')
