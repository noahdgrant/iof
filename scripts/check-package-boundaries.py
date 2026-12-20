#!/usr/bin/env python3
"""Checks two rules of how packages share code, which nothing else enforces.

Usage: check-package-boundaries.py [repository]

- Tests are private to their package. Nothing outside a directory reads a file under its
  tests/, by an edge scripts/check-path-edges.py finds in the code: a Cargo path dependency,
  add_subdirectory or include() in CMake, or include_str!, include_bytes! or #[path] in Rust.
  The top-level tests/ holds packages of its own, so there the package is tests/<name>. Test
  code another package uses goes through a feature, as iof-protocol's test-support does, or
  a package of its own, such as agent/test-support or server/iof-server-test-support.
- A library compiles in no path. No code under a Cargo package's src/ names
  CARGO_MANIFEST_DIR, but for test code: a module declared after #[cfg(test)], in the same
  file or as a file of its own. sccache hands one checkout a library another checkout built,
  so the path would name the other checkout. Find the file at run time instead, as
  iof_protocol::vectors::path does. Tests, examples and build scripts are built in their own
  checkout and may name it.

scripts/check.sh runs it on every run, whatever the parts, as any part's files can break it;
the docs part runs its test.

Exits 0 when both hold, 1 naming each place that breaks one.
"""
import importlib.util
import os
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location('path_edges', HERE / 'check-path-edges.py')
edges = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(edges)

# A module that only tests build: #[cfg(test)], perhaps with other attributes, then mod.
TEST_MOD = re.compile(r'#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])')


def tests_owner(path):
    """The directory whose tests hold path, or None when path is in no tests/."""
    parts = path.split('/')
    if 'tests' not in parts:
        return None
    last = len(parts) - 1 - parts[::-1].index('tests')
    if last > 0:
        return '/'.join(parts[:last])
    # The top-level tests/: each folder of it is a package of its own.
    return '/'.join(parts[:2]) if len(parts) > 2 else None


def private_tests(tree):
    found = [*edges.cargo_edges(tree), *edges.cmake_edges(tree), *edges.rust_edges(tree)]
    for edge in found:
        owner = tests_owner(edge.target)
        if owner is None or edge.reader == owner or edge.reader.startswith(owner + '/'):
            continue
        if tests_owner(edge.reader + '/') == owner:
            continue
        yield (f'{edge.source}: reads {edge.target}, a test file of {owner}, by {edge.why}. '
               'Tests are private to their package: share test code through a feature or a '
               'package of its own')


def code_only(text, strings=True):
    """text with its comments blanked, and its strings' contents too unless strings is
    False, keeping every offset."""
    out, i, n = list(text), 0, len(text)
    while i < n:
        if text.startswith('//', i):
            j = text.find('\n', i)
            j = n if j < 0 else j
            out[i:j] = ' ' * (j - i)
            i = j
        elif text.startswith('/*', i):
            j = text.find('*/', i + 2)
            j = n if j < 0 else j + 2
            out[i:j] = [c if c == '\n' else ' ' for c in text[i:j]]
            i = j
        elif text[i] == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == '\\' else 1
            if strings:
                out[i + 1:j] = [c if c == '\n' else ' ' for c in text[i + 1:j]]
            i = j + 1
        else:
            i += 1
    return ''.join(out)


def test_spans(code):
    """The (start, end) offsets of each inline #[cfg(test)] module's body, and the names of
    those declared as files of their own."""
    spans, files = [], set()
    for found in TEST_MOD.finditer(code):
        if found.group(2) == ';':
            files.add(found.group(1))
            continue
        depth, i = 1, found.end()
        while i < len(code) and depth:
            depth += {'{': 1, '}': -1}.get(code[i], 0)
            i += 1
        spans.append((found.start(), i))
    return spans, files


def parents(path):
    """The files that may declare path as a module."""
    folder, name = os.path.split(path)
    if name == 'mod.rs':
        folder, name = os.path.split(folder)
        name += '.rs'
    stem = name[:-3]
    return stem, [os.path.join(folder, 'mod.rs'), os.path.join(folder, 'lib.rs'),
                  os.path.join(folder, 'main.rs'), folder + '.rs']


def test_only_file(tree, path, seen=()):
    """Whether path is a module only tests build: declared after #[cfg(test)], or inside one."""
    stem, candidates = parents(path)
    for parent in candidates:
        if parent == path or parent in seen or parent not in tree.file_set:
            continue
        code = code_only(tree.read(parent))
        spans, files = test_spans(code)
        if stem in files:
            return True
        if re.search(rf'(?:pub(?:\([^)]*\))?\s+)?mod\s+{stem}\s*;', code):
            return test_only_file(tree, parent, (*seen, path))
    return False


def manifest_dir_in_libraries(tree):
    for path in tree.files:
        if not path.endswith('.rs'):
            continue
        package = edges.package_of(tree, path)
        if package is None or not path.startswith(os.path.join(package, 'src') + '/'):
            continue
        text = tree.read(path)
        if 'CARGO_MANIFEST_DIR' not in text or test_only_file(tree, path):
            continue
        spans, _ = test_spans(code_only(text))
        for found in re.finditer(r'CARGO_MANIFEST_DIR', code_only(text, strings=False)):
            at = found.start()
            if any(start <= at < end for start, end in spans):
                continue
            yield (f'{path}:{edges.line_of(text, at)}: names CARGO_MANIFEST_DIR outside test '
                   'code. A library compiles in no path: find the file at run time, as '
                   'iof_protocol::vectors::path does')


def main(root):
    tree = edges.Tree(root)
    problems = [*private_tests(tree), *manifest_dir_in_libraries(tree)]
    if problems:
        print('\n'.join(problems), file=sys.stderr)
        return 1
    print('check-package-boundaries: tests stay in their package, and no library names its path')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else '.'))
