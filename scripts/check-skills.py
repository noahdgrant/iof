#!/usr/bin/env python3
"""Checks the agent skills under skills/: each is a folder holding a SKILL.md in the Agent
Skills format, whose front matter names the folder and says when to use it. A skill links
only the newest version of a design. It is also the
eval of the firmware developer's skill, skills/iof-firmware: every name of the agent's C
interface it gives as code is declared in a header under agent/core/include or
agent/ports/zephyr/include, every CONFIG_IOF_ setting it gives is one agent/ports/zephyr/Kconfig
defines, and it names every number setting of that file that has no default, so a setting
added without one is one the skill asks the firmware developer for. The evals of the other
skills are tests of the commands they use: server/iof-cli/tests/skills.rs and
connectors/conformance/tests/suite.rs. Prints each problem and exits 1, or prints a count
and exits 0. scripts/test-check-skills.sh tests it.

Usage: check-skills.py [root]
"""
import os, pathlib, re, sys

os.chdir(sys.argv[1] if len(sys.argv) > 1 else '.')
root = pathlib.Path('.')
problems = []


def spans(text):
    """The inline code spans of a Markdown text, outside fenced blocks."""
    outside = re.sub(r'^```.*?^```', '', text, flags=re.M | re.S)
    return re.findall(r'`([^`\n]+)`', outside)


skills = sorted(p for p in (root / 'skills').iterdir() if p.is_dir()) if (root / 'skills').is_dir() else []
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

def newest_design(folder):
    """The highest version file of a design folder, such as v1.2.md."""
    versions = {tuple(int(n) for n in re.findall(r'\d+', f.stem)): f.name for f in folder.glob('v*.md')}
    return versions[max(versions)] if versions else None


for page in sorted((root / 'skills').rglob('*.md')):
    for design, version in re.findall(r'design/(\w+)/(v[\d.]+\.md)', page.read_text()):
        newest = newest_design(root / 'design' / design)
        if newest and version != newest:
            problems.append(f'{page}: links design/{design}/{version}, but the newest is {newest}')

firmware = root / 'skills/iof-firmware/SKILL.md'
if firmware.is_file():
    text = firmware.read_text()
    headers = ' '.join(p.read_text() for d in ('agent/core/include', 'agent/ports/zephyr/include')
                       for p in sorted((root / d).rglob('*.h')))
    declared = set(re.findall(r'\b\w+\b', headers))
    kconfig = (root / 'agent/ports/zephyr/Kconfig').read_text()
    settings = set(re.findall(r'^(?:menu)?config (\w+)', kconfig, re.M))
    for span in spans(text):
        if re.fullmatch(r'(iof|IOF)_\w+', span) and span not in declared:
            problems.append(f'{firmware}: `{span}` is declared in no header of the agent')
        elif re.fullmatch(r'CONFIG_IOF\w*', span) and span[len('CONFIG_'):] not in settings:
            problems.append(f'{firmware}: `{span}` is no setting of agent/ports/zephyr/Kconfig')
    named = {span for span in spans(text)}
    for block in re.split(r'^(?=(?:menu)?config )', kconfig, flags=re.M):
        setting = re.match(r'(?:menu)?config (\w+)', block)
        if setting and re.search(r'^\s+int\b', block, re.M) and not re.search(r'^\s+default\b', block, re.M):
            if f'CONFIG_{setting.group(1)}' not in named:
                problems.append(f'{firmware}: does not name CONFIG_{setting.group(1)}, which has no default')
else:
    problems.append(f'{firmware}: missing')

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'skills agree: {len(skills)} skills')
