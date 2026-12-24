#!/usr/bin/env python3
"""Checks two rules of how packages share code, which nothing else enforces.

Usage: check-package-boundaries.py [repository]

- Tests are private to their package. Nothing outside a directory reads a file under its
  tests/, by an edge the code shows for certain: a Cargo path dependency,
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

The docs part runs it, and its test.

Exits 0 when both hold, 1 naming each place that breaks one.
"""
import os
import pathlib
import re
import subprocess
import sys
import tomllib


class Edge:
    """A reader that reads a target: each a path from the repository's root, and for a
    directory whether it is read as a whole. `source` says where the code says so."""

    def __init__(self, reader, reader_dir, target, target_dir, source, why):
        self.reader, self.reader_dir = reader, reader_dir
        self.target, self.target_dir = target, target_dir
        self.source, self.why = source, why


class Tree:
    """The files of the working tree git does not ignore, and the directories that hold them."""

    def __init__(self, root):
        self.root = root
        listed = subprocess.run(
            ['git', '-C', root, 'ls-files', '-z', '--cached', '--others', '--exclude-standard'],
            check=True, capture_output=True).stdout
        self.files = sorted(f for f in os.fsdecode(listed).split('\0')
                            if f and os.path.lexists(os.path.join(root, f)))
        self.file_set = set(self.files)
        self.dirs = set()
        for f in self.files:
            parent = os.path.dirname(f)
            while parent and parent not in self.dirs:
                self.dirs.add(parent)
                parent = os.path.dirname(parent)

    def read(self, path):
        return (pathlib.Path(self.root) / path).read_text(errors='replace')

    def resolve(self, base, rel, follow=False):
        """The path from the root of rel taken from the directory base, and whether it is a
        directory; None when it leaves the tree or is not in it. With follow, links are
        followed, as the compiler follows them."""
        joined = os.path.join(self.root, base, rel)
        joined = os.path.realpath(joined) if follow else os.path.normpath(joined)
        path = os.path.relpath(joined, os.path.realpath(self.root) if follow else self.root)
        if path.startswith('..') or path == '.':
            return None
        if path in self.file_set:
            return path, False
        if path in self.dirs:
            return path, True
        return None


def line_of(text, offset):
    return text.count('\n', 0, offset) + 1


# --- Cargo ---------------------------------------------------------------------------------

DEPENDENCIES = ('dependencies', 'dev-dependencies', 'build-dependencies')


def cargo_edges(tree):
    for manifest in (f for f in tree.files if os.path.basename(f) == 'Cargo.toml'):
        package = os.path.dirname(manifest)
        text = tree.read(manifest)
        try:
            data = tomllib.loads(text)
        except tomllib.TOMLDecodeError:
            continue
        found = []  # (path, reader directory, what)
        tables = [data] + list(data.get('target', {}).values())
        for table in tables:
            for kind in DEPENDENCIES:
                for spec in table.get(kind, {}).values():
                    if isinstance(spec, dict) and 'path' in spec:
                        reader = f'{package}/tests' if kind == 'dev-dependencies' else package
                        found.append((spec['path'], reader, f'a Cargo path {kind[:-3]}y'))
        workspace = data.get('workspace', {})
        for spec in workspace.get('dependencies', {}).values():
            if isinstance(spec, dict) and 'path' in spec:
                found.append((spec['path'], package, 'a Cargo workspace dependency'))
        for member in workspace.get('members', []):
            if not any(c in member for c in '*?['):
                found.append((member, package, 'a Cargo workspace member'))
        for registry in data.get('patch', {}).values():
            for spec in registry.values():
                if isinstance(spec, dict) and 'path' in spec:
                    found.append((spec['path'], package, 'a Cargo patch'))
        for rel, reader, what in found:
            target = tree.resolve(package, rel)
            if not target:
                continue
            at = text.find(f'"{rel}"')
            line = line_of(text, at) if at >= 0 else 1
            yield Edge(reader or '.', True, target[0], target[1], f'{manifest}:{line}', what)


# --- CMake ---------------------------------------------------------------------------------

OPENS = {'if', 'foreach', 'while', 'function', 'macro', 'block'}
CLOSES = {'endif', 'endforeach', 'endwhile', 'endfunction', 'endmacro', 'endblock'}
COMMAND = re.compile(r'([A-Za-z_][A-Za-z0-9_]*)[ \t]*\(')
ARGUMENT = re.compile(r'"((?:[^"\\]|\\.)*)"|([^\s()"]+)')


def cmake_commands(text):
    """Each command of a CMake file: (name, arguments, offset). Comments are dropped."""
    text = re.sub(r'#\[(=*)\[.*?\]\1\]', lambda m: ' ' * len(m.group(0)), text, flags=re.S)
    text = re.sub(r'#[^\n]*', lambda m: ' ' * len(m.group(0)), text)
    at = 0
    while True:
        found = COMMAND.search(text, at)
        if not found:
            return
        depth, end = 1, found.end()
        while end < len(text) and depth:
            if text[end] == '(':
                depth += 1
            elif text[end] == ')':
                depth -= 1
            elif text[end] == '"':
                end = text.find('"', end + 1)
                if end < 0:
                    return
            end += 1
        body = text[found.end():end - 1]
        arguments = [a.group(1) if a.group(1) is not None else a.group(2)
                     for a in ARGUMENT.finditer(body)]
        yield found.group(1).lower(), arguments, found.start()
        at = end


def cmake_edges(tree):
    """A CMakeLists.txt, which only a build that configures it reads, reads what it adds
    and includes wherever it is configured. A .cmake file is left out, as some parts read
    one as text, and so are include directories, as a part that reads a directory may build
    its sources without configuring its CMakeLists.txt."""
    for path in (f for f in tree.files if os.path.basename(f) == 'CMakeLists.txt'):
        here = os.path.dirname(path)
        text = tree.read(path)
        known = {'CMAKE_CURRENT_LIST_DIR': here, 'CMAKE_CURRENT_SOURCE_DIR': here}

        def place(argument):
            """The path from the root the argument names, '' for the root; None when it
            cannot tell."""
            for variable, value in known.items():
                argument = argument.replace('${%s}' % variable, '/' + value)
            if '$' in argument:
                return None
            if not argument.startswith('/'):
                argument = f'/{here}/{argument}'
            path = os.path.normpath(argument.lstrip('/') or '.')
            return None if path.startswith('..') else '' if path == '.' else path

        depth = 0
        for command, arguments, offset in cmake_commands(text):
            if command in OPENS:
                depth += 1
            elif command in CLOSES:
                depth -= 1
            elif command == 'return':
                # What follows runs only where the file did not return.
                break
            if depth or command in OPENS | CLOSES or not arguments:
                continue
            source = f'{path}:{line_of(text, offset)}'
            target = place(arguments[0])
            if command == 'set' and len(arguments) == 2:
                value = place(arguments[1])
                if value is not None and (value == '' or value in tree.dirs):
                    known[arguments[0]] = value
            elif command == 'add_subdirectory' and target:
                added = f'{target}/CMakeLists.txt'
                if added in tree.file_set:
                    yield Edge(path, False, added, False, source, 'add_subdirectory')
            elif command == 'iof_builds_on':
                for folder in arguments:
                    added = f'agent/ports/{folder}/CMakeLists.txt'
                    if added in tree.file_set:
                        yield Edge(path, False, added, False, source, command)
            elif command == 'include' and target and target.endswith('.cmake'):
                if target in tree.file_set:
                    yield Edge(path, False, target, False, source, 'include')


# --- Rust ----------------------------------------------------------------------------------

INCLUDE = re.compile(r'\b(include_str|include_bytes)!\(\s*"([^"]+)"\s*\)|#\[path\s*=\s*"([^"]+)"\]')
STRING = re.compile(r'"((?:[^"\\\n]|\\.)*)"')


def package_of(tree, path):
    """The directory of the Cargo package that holds path, or None."""
    parent = os.path.dirname(path)
    while True:
        if os.path.join(parent, 'Cargo.toml') in tree.file_set:
            return parent
        if not parent:
            return None
        parent = os.path.dirname(parent)


def rust_edges(tree):
    for path in (f for f in tree.files if f.endswith('.rs')):
        here = os.path.dirname(path)
        text = tree.read(path)
        for found in INCLUDE.finditer(text):
            rel = found.group(2) or found.group(3)
            target = tree.resolve(here, rel, follow=True)
            if target:
                what = f'{found.group(1)}!' if found.group(1) else '#[path]'
                yield Edge(here, True, target[0], target[1],
                           f'{path}:{line_of(text, found.start())}', what)
        package = package_of(tree, path)
        if package is None or not path.startswith(os.path.join(package, 'tests') + '/'):
            continue
        for number, line in enumerate(text.splitlines(), 1):
            if line.lstrip().startswith('//') or INCLUDE.search(line):
                continue
            for found in STRING.finditer(line):
                rel = found.group(1)
                if '/' not in rel or ':' in rel or ' ' in rel:
                    continue
                if rel.startswith('/'):
                    if 'CARGO_MANIFEST_DIR' not in line:
                        continue
                    rel = rel.lstrip('/')
                # A test given a directory may read only some of it, which a string cannot tell.
                target = tree.resolve(package, rel)
                if target and not target[1]:
                    yield Edge(f'{package}/tests', True, target[0], False,
                               f'{path}:{number}', 'a path a test opens from its package')


# --- The rules ---------------------------------------------------------------------------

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
    found = [*cargo_edges(tree), *cmake_edges(tree), *rust_edges(tree)]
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
        package = package_of(tree, path)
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
            yield (f'{path}:{line_of(text, at)}: names CARGO_MANIFEST_DIR outside test '
                   'code. A library compiles in no path: find the file at run time, as '
                   'iof_protocol::vectors::path does')


def main(root):
    tree = Tree(root)
    problems = [*private_tests(tree), *manifest_dir_in_libraries(tree)]
    if problems:
        print('\n'.join(problems), file=sys.stderr)
        return 1
    print('check-package-boundaries: tests stay in their package, and no library names its path')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else '.'))
