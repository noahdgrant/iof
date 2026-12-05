#!/usr/bin/env python3
"""Checks the repository's documents agree: every requirement ID a document under design/
or requirements/ cites is one some requirements/iof/v*.md defines, every relative link
resolves, and the README links only approved versions. Prints each problem and exits 1,
or prints a count and exits 0. scripts/test-check-docs.sh tests it.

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
for path in documents:
    if path.parts[0] in ('design', 'requirements'):
        for cited in sorted(set(re.findall(r'IOF-\d+', path.read_text()))):
            if cited not in known:
                problems.append(f'{path}: cites {cited}, which no requirements version defines')
    for target, linked in doc_links['links'](path):
        if not linked.exists():
            problems.append(f'{path}: link to {target} does not resolve')

# The README links the approved version of each design and of the requirements.
for target in re.findall(r'\]\(((?:design|requirements)/[^)\s#]+)', (root / 'README.md').read_text()):
    if (root / target).exists() and not re.search(r'^\| Status \| Approved \|$', (root / target).read_text(), re.M):
        problems.append(f'README.md: links {target}, whose Status is not Approved')

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'documents agree: {len(known)} requirements, {len(documents)} documents')
