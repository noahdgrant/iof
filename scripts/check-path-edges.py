#!/usr/bin/env python3
"""Checks the parts' lists of patterns against the code.

Usage: check-path-edges.py [repository]

The lists (scripts/checks/<part>/paths, samples/*/*/check-paths) are written by hand. This
derives from the code the edges it can tell for certain, each a file or a directory that
reads another, and fails when a part that reads the one has no pattern for the other, so a
change to it would not run that part. It also fails on a pattern that matches no file, such as one
left behind by a file that was removed or moved, in a part's reads file too. A part reads a file when one of its patterns matches
it, and a directory as a whole when one matches a file added to it; a pattern of its reads
file, which CI leaves to another part, also covers an edge to a file. A part that names only
some files of a directory is not held to what the rest of the directory reads. The docs
part, which reads files only as text, is held to none. scripts/changed-parts.sh --readers
says which parts match.

The edges it reads from the code:

- a Cargo path dependency: a package reads the package it names, and its tests (a
  dev-dependency) read it too; a workspace reads each member it names;
- CMake: a CMakeLists.txt reads the CMakeLists.txt of a directory it adds with
  add_subdirectory and a .cmake file it includes with include(), where neither is inside an
  if(), a loop, a function or a macro, nor after a return(), and the path is a literal one
  from the file's directory, CMAKE_CURRENT_LIST_DIR, CMAKE_CURRENT_SOURCE_DIR or a variable
  the file sets to one of those; and that of each folder of agent/ports/ it names with
  iof_builds_on (agent/CMakeLists.txt);
- Rust: the directory of a source reads the file include_str!, include_bytes! or #[path]
  names;
- a test of a Cargo package (a file under its tests/) reads the file a string of it names by
  a path from the package, which is where cargo runs it, or from CARGO_MANIFEST_DIR;
- a Dockerfile reads what COPY and ADD take from the build context, its own directory, in the
  stages that every target of it builds.

Exits 0 when every edge has its pattern and every pattern a file, 1 naming each edge that has
no pattern, with the pattern that belongs there, and each pattern that has no file, and 2 when it cannot read the lists.
"""
import os
import pathlib
import re
import subprocess
import sys
import tomllib

# A file no one writes, which stands for any file added to a directory.
PROBE = 'iof-edge-probe'
# The docs part reads the files it names as text, for the documents that quote them, and
# builds none of them, so it reads nothing through them.
TEXT_READERS = {'docs'}


class Edge:
    """A reader that reads a target: each a path from the repository's root, and for a
    directory whether it is read as a whole. `source` says where the code says so."""

    def __init__(self, reader, reader_dir, target, target_dir, source, why):
        self.reader, self.reader_dir = reader, reader_dir
        self.target, self.target_dir = target, target_dir
        self.source, self.why = source, why


def probe(path, is_dir):
    """The path a pattern must match to read it: for a directory, a file added to it."""
    return f'{path}/{PROBE}' if is_dir else path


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


# --- Dockerfile ----------------------------------------------------------------------------

def docker_instructions(text):
    """Each instruction of a Dockerfile, its continued lines joined: (line, words)."""
    number, start, pending = 0, 0, ''
    for number, line in enumerate(text.splitlines(), 1):
        if not pending and (not line.strip() or line.lstrip().startswith('#')):
            continue
        if not pending:
            start = number
        if line.rstrip().endswith('\\'):
            pending += line.rstrip()[:-1] + ' '
            continue
        yield start, (pending + line).split()
        pending = ''


def docker_edges(tree):
    for path in (f for f in tree.files if os.path.basename(f) == 'Dockerfile'):
        here = os.path.dirname(path)
        stages, needs, copies = [], {}, {}
        for number, words in docker_instructions(tree.read(path)):
            instruction = words[0].upper()
            if instruction == 'FROM':
                rest = [w for w in words[1:] if not w.startswith('--')]
                name = rest[2].lower() if len(rest) >= 3 and rest[1].upper() == 'AS' else str(len(stages))
                stages.append(name)
                needs[name] = {rest[0].lower()} if rest and rest[0].lower() in needs else set()
                copies[name] = []
            elif instruction in ('COPY', 'ADD') and stages:
                stage = stages[-1]
                taken = [w for w in words[1:] if w.startswith('--from=')]
                if taken:
                    needs[stage].add(taken[0][len('--from='):].lower())
                    continue
                sources = [w for w in words[1:] if not w.startswith('--')][:-1]
                copies[stage] += [(number, s) for s in sources]
        if not stages:
            continue

        def built(stage, seen=None):
            seen = seen if seen is not None else set()
            if stage in seen or stage not in needs:
                return seen
            seen.add(stage)
            for other in needs[stage]:
                built(other, seen)
            return seen

        targets = [s for s in stages if not any(s in needs[o] for o in stages)]
        always = set.intersection(*(built(t) for t in targets))
        for stage in stages:
            if stage not in always:
                continue
            for number, source in copies[stage]:
                if any(c in source for c in '*?[') or '://' in source:
                    continue
                target = tree.resolve(here, source)
                if target:
                    yield Edge(path, False, target[0], target[1], f'{path}:{number}',
                               f'COPY in a stage every target of {path} builds')


# --- The check -----------------------------------------------------------------------------

def ere(path):
    return re.sub(r'([.^$*+?()\[\]{}|\\])', r'\\\1', path)


def owners(root, paths):
    """For each path, the owners of the patterns that match it (scripts/changed-parts.sh)."""
    found = subprocess.run([os.path.join(root, 'scripts/changed-parts.sh'), '--readers'],
                           cwd=root, input=b''.join(os.fsencode(p) + b'\0' for p in paths),
                           capture_output=True)
    if found.returncode != 0:
        sys.stderr.write(os.fsdecode(found.stderr))
        raise SystemExit(2)
    matched = {path: set() for path in paths}
    for entry in os.fsdecode(found.stdout).split('\0')[:-1]:
        owner, path = entry.split('\t', 1)
        matched[path].add(owner)
    return matched


def read_by_reads(tree, paths):
    """For each path, the parts a pattern of whose reads file (scripts/checks/<part>/reads)
    matches it. A part reads such a file though CI leaves it to another part, so it covers an
    edge to it; it does not make the part read what the file reads."""
    patterns = []
    for path in tree.files:
        found = re.fullmatch(r'scripts/checks/([^/]+)/reads', path)
        if not found:
            continue
        for line in tree.read(path).splitlines():
            if line and not line.startswith('#'):
                patterns.append((found.group(1), re.compile(line)))
    return {path: {part for part, pattern in patterns if pattern.search(path)} for path in paths}


def where(tree, part, target, is_dir):
    """Where a pattern for the part's reading of target belongs, and the pattern."""
    parts = target.split('/')
    if len(parts) > 3 and parts[0] == 'samples':
        sample = '/'.join(parts[:3])
        if f'{sample}/check-paths' in tree.file_set:
            rest = '/'.join(parts[3:])
            return f'{sample}/check-paths', f'{part} ^{ere(rest)}' + ('/' if is_dir else '$')
    return f'scripts/checks/{part}/paths', f'^{ere(target)}' + ('/' if is_dir else '$')


def dead_patterns(tree):
    """A message for each pattern of the lists that matches no file."""
    for path in tree.files:
        sample = re.fullmatch(r'(samples/[^/]+/[^/]+/)check-paths', path)
        # shared-paths.txt and a check-paths file name an owner before each pattern.
        owned = bool(sample) or path == 'scripts/checks/shared-paths.txt'
        if not owned and not re.fullmatch(r'scripts/checks/[^/]+/(paths|reads)', path):
            continue
        prefix = sample.group(1) if sample else ''
        for number, line in enumerate(tree.read(path).splitlines(), 1):
            if not line or line.startswith('#'):
                continue
            pattern = line.split(None, 1)[1] if owned else line
            found = re.compile(pattern.removeprefix('!'))
            if not any(f.startswith(prefix) and found.search(f[len(prefix):]) for f in tree.files):
                yield f'{path}:{number}: no file matches {pattern}; remove the line or correct it'


def main(root):
    tree = Tree(root)
    edges = [*cargo_edges(tree), *cmake_edges(tree), *rust_edges(tree), *docker_edges(tree)]
    paths = sorted({probe(e.reader, e.reader_dir) for e in edges}
                   | {probe(e.target, e.target_dir) for e in edges})
    matched = owners(root, paths)
    in_reads = read_by_reads(tree, paths)
    missing = {}
    for edge in edges:
        target = matched[probe(edge.target, edge.target_dir)] | in_reads[probe(edge.target, edge.target_dir)]
        if 'all' in target:
            continue
        for part in sorted(matched[probe(edge.reader, edge.reader_dir)] - {'all', 'none'} - TEXT_READERS):
            if part in target:
                continue
            key = (part, edge.target)
            if key in missing:
                continue
            reads = f'{edge.reader}/ as a whole' if edge.reader_dir else edge.reader
            shown = edge.target + ('/' if edge.target_dir else '')
            listed, pattern = where(tree, part, edge.target, edge.target_dir)
            missing[key] = (f'{shown}: the {part} part reads {reads}, which reads it '
                            f'({edge.source}: {edge.why}), but no pattern of {listed} matches '
                            f'it; add: {pattern}')
    messages = [missing[k] for k in sorted(missing)] + list(dead_patterns(tree))
    if messages:
        print('\n'.join(messages), file=sys.stderr)
        return 1
    print(f'check-path-edges: the lists hold all {len(edges)} edges found in the code')
    return 0


if __name__ == '__main__':
    sys.exit(main(os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else '.')))
