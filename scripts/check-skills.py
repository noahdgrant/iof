#!/usr/bin/env python3
"""Checks the agent skills under skills/: each is a folder holding a SKILL.md in the Agent
Skills format, whose front matter names the folder and says when to use it.

It is also the eval of the firmware developer's skill, skills/iof-firmware, and of the
guide of each platform in PLATFORMS, below:

- every name of the agent a platform's reference or guide gives (iof_..., IOF_...,
  CONFIG_IOF...), in text or in a code block, is one that platform has, and every one
  SKILL.md or docs/firmware.md gives is one every platform has;
- every setting with no default is named: by the platform's guide, and by its reference,
  or for a setting every platform has, by SKILL.md. Those are the number settings of the
  platform's Kconfig with no default, or else the macros its sources and the core's stop
  the build without;
- each platform has a reference that SKILL.md links, and a guide;
- every skill's links work once its folder is copied: each stays in the folder or is a URL
  of this repository pinned to the release, to a file and heading that exist, which
  release-please moves to the next release.

The evals of the other skills are tests of the commands they use:
server/iof-cli/tests/skills.rs and tests/conformance/tests/suite.rs. Prints each problem
and exits 1, or prints a count and exits 0. scripts/test-check-skills.sh tests it.

Usage: check-skills.py [root]
"""
import json
import os
import pathlib
import re
import sys

REPOSITORY = 'https://github.com/noahdgrant/iof'
SKILL = pathlib.Path('skills/iof-firmware')
# What every platform shares, which the guides link.
SHARED_GUIDE = pathlib.Path('docs/firmware.md')


class Platform:
    def __init__(self, guide, ports=(), kconfig=None, sources=None, code=()):
        self.guide = pathlib.Path(guide)
        # Its folders under agent/ports: their headers, sources and build files.
        self.ports = ports
        self.kconfig = kconfig
        # The sources whose `#error "Define ..."` lines name its settings.
        self.sources = [f'agent/ports/{port}/src' for port in ports] if sources is None else sources
        # Other code whose names a document for it may give.
        self.code = code


# The one list of platforms: a reference of the skill and a guide for each.
PLATFORMS = {
    'bare-metal': Platform('docs/bare-metal.md', ('chip', 'baremetal')),
    'esp-idf': Platform('docs/esp-idf.md', ('chip', 'freertos-common', 'esp-idf/iof'),
                        kconfig='agent/ports/esp-idf/iof/Kconfig',
                        sources=['agent/ports/freertos-common/src/freertos_serial.c']),
    'freertos': Platform('docs/freertos.md', ('chip', 'freertos-common', 'freertos')),
    'linux': Platform('docs/linux.md', ('posix',)),
    'nuttx': Platform('docs/nuttx.md', ('posix', 'nuttx')),
    'rust': Platform('agent/rust/README.md', code=('agent/rust',)),
    'threadx': Platform('docs/threadx.md', ('chip', 'threadx')),
    'zephyr': Platform('docs/zephyr.md', ('zephyr',), kconfig='agent/ports/zephyr/Kconfig',
                       sources=['agent/ports/zephyr/src/serial.c']),
}

NAME = re.compile(r'\b(?:CONFIG_IOF\w*|(?:iof|IOF)_\w+)')
FILE_NAME = re.compile(r'[\w./-]*\.(?:h|c|rs|md|py|sh|cmake|toml|conf|yml|yaml|bin|inc|txt)\b')
LINK = re.compile(r'\]\(([^)\s]+)\)')
VERSION = re.compile(r'\b\d+\.\d+\.\d+\b')
MARKED = re.compile(r'<!-- x-release-please-start-version -->(.*?)<!-- x-release-please-end -->', re.S)
# A reference definition, `[label]: target`, and a use of one, `[text][label]`.
DEFINITION = re.compile(r'^\[([^\]]+)\]:\s+(\S+)\s*$', re.M)
REFERENCE = re.compile(r'\]\[([^\]]+)\]')
# Every version on a line, as release-please finds them: in `v0.2.0` too.
ANY_VERSION = re.compile(r'\d+\.\d+\.\d+')
FENCE = re.compile(r'^```.*?^```', re.M | re.S)

problems = []


def files(*folders):
    for folder in map(pathlib.Path, folders):
        if folder.is_file():
            yield folder
        else:
            yield from sorted(p for p in folder.rglob('*') if p.is_file() and 'target' not in p.parts)


def words(paths, suffixes=None):
    found = set()
    for path in paths:
        if suffixes is None or path.suffix in suffixes or path.name == 'CMakeLists.txt':
            found |= set(re.findall(r'\b\w+\b', path.read_text(errors='replace')))
    return found


def stops_without(paths):
    """The macros the sources stop the build without."""
    found = []
    for path in paths:
        for message in re.findall(r'^\s*#\s*error "Define ([^"]*)"', path.read_text(errors='replace'), re.M):
            found += re.findall(r'\bIOF_\w+', message)
    return found


def kconfig_settings(path):
    """(every setting, the number settings with no default) of a Kconfig file, or none."""
    every, unset = [], []
    if path is not None and pathlib.Path(path).is_file():
        for block in re.split(r'^(?=(?:menu)?config )', pathlib.Path(path).read_text(), flags=re.M):
            setting = re.match(r'(?:menu)?config (\w+)', block)
            if setting:
                every.append(setting.group(1))
                if re.search(r'^\s+int\b', block, re.M) and not re.search(r'^\s+default\b', block, re.M):
                    unset.append(setting.group(1))
    return every, unset


def core_names():
    """The names of the agent every platform has."""
    return (words(files('agent/core/include')) | words(files('agent/core'), {'.cmake'})
            | set(stops_without(files('agent/core/src'))))


def names_of(platform):
    """(the names a document for `platform` may give, its settings with no default)."""
    ports = [f'agent/ports/{port}' for port in platform.ports]
    known = words(files('agent/core/include', *(f'{port}/include' for port in ports)))
    known |= words(files('agent/core', 'agent/download.cmake', 'agent/zcbor.cmake', *ports), {'.cmake'})
    known |= words(files(*platform.code), {'.rs'})
    every, unset = kconfig_settings(platform.kconfig)
    known |= {f'CONFIG_{name}' for name in every}
    own = stops_without(files(*platform.sources))
    if platform.kconfig is None:
        own = stops_without(files('agent/core/src')) + own
    known |= set(own)
    required = list(dict.fromkeys([f'CONFIG_{name}' for name in unset] + own))
    return known, required


def check_names(path, text, known, where):
    """Every name of the agent in `text` is in `known`, or one the text itself sets."""
    scanned = FILE_NAME.sub(' ', LINK.sub(']', re.sub(r'https?://[^\s)]+', ' ', text)))
    own = set(re.findall(r'\bset\((\w+)', text))
    for name in dict.fromkeys(NAME.findall(scanned)):
        # A flag's constant is written from the firmware's own flag files.
        if name not in known and name not in own and not name.startswith('IOF_FLAG_'):
            problems.append(f'{path}: {name} is no name {where}')


def check_named(path, text, required):
    for name in required:
        if not re.search(rf'\b{name}\b', text):
            problems.append(f'{path}: does not name {name}, which has no default')


def check_firmware_skill():
    skill = SKILL / 'SKILL.md'
    if not skill.is_file():
        problems.append(f'{skill}: missing')
        return
    shared = skill.read_text()
    for path in (skill, SHARED_GUIDE):
        if path.is_file():
            check_names(path, path.read_text(), core_names(), 'every platform has')
        else:
            problems.append(f'{path}: missing')
    references = SKILL / 'references'
    for path in sorted(references.glob('*.md')):
        if path.stem not in PLATFORMS:
            problems.append(f'{path}: no platform of scripts/check-skills.py')
    for name, platform in PLATFORMS.items():
        known, required = names_of(platform)
        reference = references / f'{name}.md'
        for path, also in ((reference, shared), (platform.guide, '')):
            if not path.is_file():
                problems.append(f'{path}: missing')
                continue
            text = path.read_text()
            check_names(path, text, known, f'of the agent on {name}')
            check_named(path, text + also, required)
        if f'](references/{name}.md)' not in shared:
            problems.append(f'{skill}: does not link references/{name}.md')


def anchors(path):
    """The anchor GitHub gives each heading of a Markdown file."""
    outside = re.sub(r'^```.*?^```', '', path.read_text(), flags=re.M | re.S)
    return {re.sub(r'[^\w\- ]', '', heading.strip().lower()).replace(' ', '-')
            for heading in re.findall(r'^#+ (.*)$', outside, re.M)}


def check_links():
    manifest = pathlib.Path('.release-please-manifest.json')
    config = pathlib.Path('release-please-config.json')
    if not manifest.is_file() or not config.is_file():
        problems.append(f'{manifest} or {config}: missing')
        return
    version = json.loads(manifest.read_text())['.']
    bumped = {extra['path'] for extra in json.loads(config.read_text())['packages']['.']['extra-files']}
    for path in sorted(pathlib.Path('skills').glob('*/**/*.md')):
        folder = pathlib.Path(*path.parts[:2])
        text = path.read_text()
        marked = ''.join(MARKED.findall(text))
        for found in VERSION.findall(marked):
            if found != version:
                problems.append(f'{path}: {found} is between the x-release-please markers, '
                                'where a release overwrites it')
        # A release tag outside the markers stays behind when a release moves the rest.
        for found in sorted(set(re.findall(r'\bv\d+\.\d+\.\d+\b', MARKED.sub('', text)))):
            problems.append(f'{path}: {found} is outside the x-release-please markers, so a '
                            'release leaves it behind')
        # release-please moves only the first version on each line between the markers.
        for line in marked.splitlines():
            if len(ANY_VERSION.findall(line)) > 1:
                problems.append(f'{path}: a line between the x-release-please markers holds more '
                                f'than one version, and a release moves only the first: {line.strip()[:60]}')
        prose = FENCE.sub('', text)
        defined = {label.lower(): target for label, target in DEFINITION.findall(prose)}
        for label in sorted(set(REFERENCE.findall(prose))):
            if label.lower() not in defined:
                problems.append(f'{path}: [{label}] has no reference definition')
        pinned = False
        inline = LINK.findall(text)
        for target in inline + list(defined.values()):
            if target.startswith('#'):
                continue
            url = re.match(rf'{re.escape(REPOSITORY)}/(?:blob|tree)/([^/#]+)/?([^#]*)(?:#(.*))?$', target)
            if url and target in inline:
                pinned = True
                problems.append(f'{path}: {target}: pin a link in a reference definition, one to a '
                                'line between the x-release-please markers, so that a release moves it')
                continue
            if url:
                pinned = True
                tag, linked, anchor = url.groups()
                if tag != f'v{version}':
                    problems.append(f'{path}: {target}: not pinned to v{version}')
                    continue
                if target not in marked:
                    problems.append(f'{path}: {target} is outside the x-release-please markers')
                if not pathlib.Path(linked).exists():
                    problems.append(f'{path}: {target}: {linked} does not exist')
                elif anchor and anchor not in anchors(pathlib.Path(linked)):
                    problems.append(f'{path}: {target}: {linked} has no heading #{anchor}')
            elif not re.match(r'[a-z]+:', target):
                linked = pathlib.Path(os.path.normpath(path.parent / target.split('#')[0]))
                if not linked.is_relative_to(folder):
                    problems.append(f"{path}: {target} leaves the skill's folder, so it breaks in a copy")
                elif not linked.exists():
                    problems.append(f'{path}: {target} does not exist')
        if pinned and path.as_posix() not in bumped:
            problems.append(f'{path}: has a pinned link but is not in the extra-files of {config}')


def main():
    os.chdir(sys.argv[1] if len(sys.argv) > 1 else '.')
    root = pathlib.Path('skills')
    skills = sorted(p for p in root.iterdir() if p.is_dir()) if root.is_dir() else []
    if not skills:
        problems.append('skills/: no skill')
    for folder in skills:
        path = folder / 'SKILL.md'
        if not path.is_file():
            problems.append(f'{folder}: no SKILL.md')
            continue
        match = re.match(r'---\n(.*?)\n---\n', path.read_text(), re.S)
        fields = dict(re.findall(r'^(\w+): *(.*)$', match.group(1), re.M)) if match else {}
        if fields.get('name') != folder.name:
            problems.append(f'{path}: front matter name is {fields.get("name")!r}, not the folder name {folder.name!r}')
        elif not re.fullmatch(r'[a-z0-9]+(-[a-z0-9]+)*', folder.name) or len(folder.name) > 64:
            problems.append(f'{path}: name {folder.name!r} is not lowercase words joined by hyphens, at most 64 characters')
        if not fields.get('description'):
            problems.append(f'{path}: front matter has no description')
        elif len(fields['description']) > 1024:
            problems.append(f'{path}: description is longer than 1024 characters')

    if skills:
        check_firmware_skill()
        check_links()

    if problems:
        print('\n'.join(problems))
        sys.exit(1)
    print(f'skills agree: {len(skills)} skills')


main()
