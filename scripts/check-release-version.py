#!/usr/bin/env python3
"""Checks that every manifest carries the release version and is one release-please bumps.

The version is the one .release-please-manifest.json gives the repository. A manifest
carries it in each of these places, and each must equal it:

    Cargo.toml   the package version, and the version of each path dependency, of
                 any kind (dependencies, dev-dependencies, build-dependencies)
    Cargo.lock   the version of each package of the repository (one with no source)
    pom.xml      the project version
    idf_component.yml
                 an ESP-IDF component's version, on a line release-please finds by
                 its comment, # x-release-please-version

Each file with such a place must be in the extra-files of release-please-config.json,
and a Cargo.toml path dependency or a Cargo.lock package must be named in one of that
file's jsonpaths, a path dependency with its table, so that a release bumps it with the
rest. Otherwise a release would
leave it behind, and a released build would report the wrong version, or cargo would
refuse a lock file that no longer matches. Files under research/spikes/ and build output are not
released and are skipped.

Usage: check-release-version.py [<repository>]    (default: this repository)
"""
import json
import os
import pathlib
import re
import sys
import tomllib
import xml.etree.ElementTree as ElementTree

SKIPPED = {'.git', 'target', 'node_modules', 'spikes', 'build', 'managed_components'}
MARKER = '# x-release-please-version'
# Each table of dependencies, and what a problem calls one of its entries.
DEPENDENCY_TABLES = {
    'dependencies': 'dependency',
    'dev-dependencies': 'dev-dependency',
    'build-dependencies': 'build-dependency',
}


def cargo_toml(data):
    """(what, name, version) for each place in a Cargo.toml that carries the version."""
    package = data.get('package', {})
    if 'version' in package:
        yield 'package', package['name'], package['version']
    for table, what in DEPENDENCY_TABLES.items():
        for name, spec in data.get(table, {}).items():
            if isinstance(spec, dict) and 'path' in spec and 'version' in spec:
                yield what, name, spec['version']


def cargo_lock(data):
    """(what, name, version) for each package of the repository in a Cargo.lock."""
    for package in data.get('package', []):
        if 'source' not in package:
            yield 'package', package['name'], package['version']


def pom_xml(path):
    """(what, name, version) for the project version of a pom.xml."""
    for child in ElementTree.parse(path).getroot():
        if child.tag.rsplit('}', 1)[-1] == 'version':
            yield 'project', None, (child.text or '').strip()


def idf_component(path):
    """(what, name, version) for the version of an idf_component.yml, the one at the
    start of a line: an indented one is a dependency's."""
    for line in path.read_text().splitlines():
        found = re.match(r"""version:\s*["']?([^"'\s#]+)""", line)
        if found:
            marked = line.rstrip().endswith(MARKER)
            yield 'component' if marked else 'unmarked component', None, found[1]


def bumped(jsonpath, what, name):
    """Whether a jsonpath of release-please-config.json names this place's version."""
    if what == 'package':
        return f"'{name}'" in jsonpath
    table = next(table for table, each in DEPENDENCY_TABLES.items() if each == what)
    return any(f"{prefix}['{name}'].version" == jsonpath for prefix in (f'$.{table}', f"$['{table}']"))


def places(path):
    if path.name == 'Cargo.toml':
        return list(cargo_toml(tomllib.loads(path.read_text())))
    if path.name == 'Cargo.lock':
        return list(cargo_lock(tomllib.loads(path.read_text())))
    if path.name == 'idf_component.yml':
        return list(idf_component(path))
    return list(pom_xml(path))


def manifests(root):
    for directory, subdirectories, files in os.walk(root):
        subdirectories[:] = sorted(d for d in subdirectories if d not in SKIPPED)
        for name in sorted(files):
            if name in ('Cargo.toml', 'Cargo.lock', 'pom.xml', 'idf_component.yml'):
                yield pathlib.Path(directory, name)


def main():
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).parent.parent)
    version = json.loads((root / '.release-please-manifest.json').read_text())['.']
    config = json.loads((root / 'release-please-config.json').read_text())
    jsonpaths = {}
    for extra in config['packages']['.']['extra-files']:
        jsonpaths.setdefault(extra['path'], []).append(extra.get('jsonpath', ''))

    problems = []
    for relative in sorted(jsonpaths):
        if not (root / relative).is_file():
            problems.append(f'{relative}: in the extra-files but missing')
    checked = 0
    for path in manifests(root):
        relative = path.relative_to(root).as_posix()
        found = places(path)
        if not found:
            continue
        checked += 1
        if relative not in jsonpaths:
            problems.append(f'{relative}: not in the extra-files of release-please-config.json')
            continue
        for what, name, carried in found:
            if what == 'unmarked component':
                problems.append(f'{relative}: its version line lacks {MARKER}')
                what = 'component'
            label = what if name is None else f'{what} {name}'
            if carried != version:
                problems.append(f'{relative}: {label} is {carried}, not {version}')
            if path.name == 'Cargo.lock' or what in DEPENDENCY_TABLES.values():
                if not any(bumped(jsonpath, what, name) for jsonpath in jsonpaths[relative]):
                    problems.append(f'{relative}: {label} is not named in its jsonpath')

    if problems:
        print('\n'.join(problems))
        sys.exit(1)
    print(f'release version {version}: {checked} files agree')


main()
