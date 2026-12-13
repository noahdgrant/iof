#!/usr/bin/env python3
"""Writes each relative link of the repository's documents on stdout, one a line, as
`<document>\t<target>\t<linked path>`, the only place the links are found.

The documents are the *.md files under the current directory, outside any directory
whose name starts with a dot and any target/ directory, Cargo's build output, where
`cargo package` copies a package's README, and any node_modules/ directory, the packages npm
installs. A link is a Markdown `](target)`; a target that is a URL,
an address or a fragment of the same document is left out. The linked path is the target
resolved against the document's directory, without its fragment.

The docs part of the checks checks each linked path exists, and
scripts/test-changed-parts.sh checks a change to each linked file runs the docs part.

Usage: doc-links.py
"""
import os
import pathlib
import re


SKIPPED = ('node_modules', 'target')


def documents(root=pathlib.Path('.')):
    """The documents under root, in order."""
    return sorted(
        p for p in root.rglob('*.md')
        if not any(part.startswith('.') or part in SKIPPED for part in p.relative_to(root).parts)
    )


def links(document):
    """The (target, linked path) of each relative link in document, in order."""
    for target in re.findall(r'\]\(([^)\s]+)\)', document.read_text()):
        if re.match(r'^(https?:|mailto:|#)', target):
            continue
        yield target, pathlib.Path(os.path.normpath(document.parent / target.split('#')[0]))


if __name__ == '__main__':
    for document in documents():
        for target, linked in links(document):
            print(f'{document}\t{target}\t{linked}')
