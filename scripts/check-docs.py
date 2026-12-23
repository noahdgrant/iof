#!/usr/bin/env python3
"""Checks the repository's documents agree: every requirement ID a document under design/
or requirements/ cites is one requirements/iof.md defines, every relative link resolves
(a decision's only as the decision adds it), the README links a design or the requirements
by its living document or its folder, not by a decision, each row of its platform table
links a sample, every sample has a README.md, each guarantee in docs/poor-links.md names a
test that exists, design/ and requirements/ hold only living documents and decisions,
every route of the operator API is in a table of the server or roles design, every webhook
event in the webhooks design and every key of the server's configuration file in the
server design, and each decision is named by a date and a topic, has a Status, and is not
edited once Accepted but for its Status. Prints each problem and exits 1, or prints a
count and exits 0. scripts/test-check-docs.sh tests it.

A living document is design/<area>.md or requirements/<name>.md, edited in place. A
decision, an ADR, is design/<area>/decisions/<date>-<topic>.md, or the same under
requirements/<name>/. Whether an Accepted decision was edited, and which links a decision
adds, is checked against a base commit: the one IOF_DOCS_BASE names, none when it is set
but empty, in a pull request's CI (GITHUB_BASE_REF is set) the base branch as HEAD, the
pull request's merge, was merged into it, fetched from origin if need be, or else where
HEAD left origin/main. Without one, those two checks are skipped, and it says so.

Usage: check-docs.py [root]
"""
import datetime, json, os, pathlib, re, runpy, subprocess, sys

# Check the repository at the directory given, or the current one.
here = pathlib.Path(__file__).resolve().parent
os.chdir(sys.argv[1] if len(sys.argv) > 1 else '.')

# The documents and their links, as scripts/doc-links.py finds them.
doc_links = runpy.run_path(str(here / 'doc-links.py'))
root = pathlib.Path('.')
STATUS = re.compile(r'^\| Status \| (.*) \|$', re.M)
# What a decision's Status may be. A decision that replaces another sets the other's to
# "Superseded by" and a link to it.
STATUSES = re.compile(r'Proposed|Accepted|Rejected|Superseded by \[[^\]]+\]\([^)]+\)')
LIVING = re.compile(r'(design|requirements)/[^/]+\.md')
DECISION = re.compile(r'(design|requirements)/[^/]+/decisions/[^/]+\.md')
NAME = re.compile(r'(\d{4}-\d{2}-\d{2})-[a-z0-9]+(-[a-z0-9]+)*\.md')

# An ID is never renumbered or reused, so the requirements keep every one they defined.
requirements = root / 'requirements/iof.md'
defined = re.findall(r'^\| (IOF-\d+) \|', requirements.read_text(), re.M) if requirements.exists() else []
known = set(defined)
problems = [] if known else ['requirements/iof.md: defines no requirement']
problems += [f'requirements/iof.md: defines {name} {defined.count(name)} times' for name in sorted(known) if defined.count(name) > 1]

documents = doc_links['documents'](root)


def git(*args):
    """What git prints, or None when it fails."""
    run = subprocess.run(['git', *args], capture_output=True, text=True)
    return run.stdout if run.returncode == 0 else None


def base_commit():
    """The commit an Accepted decision is compared with, or None."""
    if 'IOF_DOCS_BASE' in os.environ:
        return os.environ['IOF_DOCS_BASE'] or None
    if os.environ.get('GITHUB_BASE_REF'):
        # The parents as the commit itself names them: git leaves out those a shallow clone lacks.
        parents = re.findall(r'^parent (.+)$', (git('cat-file', 'commit', 'HEAD') or '').split('\n\n')[0], re.M)
        if len(parents) != 2:
            problems.append("HEAD is not the pull request's merge, so there is no base branch to compare the decisions with")
            return None
        if git('cat-file', '-e', parents[0] + '^{commit}') is None and \
                git('fetch', '-q', '--depth=1', 'origin', parents[0]) is None:
            problems.append(f'cannot fetch the base commit {parents[0]} from origin, to compare the decisions with')
            return None
        return parents[0]
    found = git('merge-base', 'HEAD', 'origin/main')
    if not found:
        return None
    found = found.strip()
    head = (git('rev-parse', 'HEAD') or '').strip()
    if found != head:
        return found
    # HEAD is on main, as on a push to it: compare with the main before it, so the commit
    # that brings a decision in has its links checked, even when the pull request's own run
    # was on a merge older than the one that landed.
    parent = re.search(r'^parent (.+)$', (git('cat-file', 'commit', 'HEAD') or '').split('\n\n')[0], re.M)
    if not parent:
        return None
    if git('cat-file', '-e', parent.group(1) + '^{commit}') is None and \
            git('fetch', '-q', '--depth=1', 'origin', parent.group(1)) is None:
        problems.append(f'cannot fetch the commit before HEAD, {parent.group(1)}, to compare the decisions with')
        return None
    print(f'docs: HEAD is on main, so the decisions are compared with the commit before it, {parent.group(1)[:12]}')
    return parent.group(1)


base = base_commit()


def at_base(name):
    """The text of a file at the base commit, or None when it was not there."""
    return git('show', f'{base}:{name}')


# A decision keeps the links it had when it was written, as a citation does: what they
# named may move since, and an Accepted decision cannot follow it. So a decision's links
# are checked only as they are added, the links of a new decision and those a change to
# one adds, such as the successor a Status of "Superseded by" names. Every other
# document's links are checked as they are.
for path in documents:
    if path.parts[0] in ('design', 'requirements'):
        for cited in sorted(set(re.findall(r'IOF-\d+', path.read_text()))):
            if cited not in known:
                problems.append(f'{path}: cites {cited}, which requirements/iof.md does not define')
    kept = set()
    if DECISION.fullmatch(path.as_posix()):
        if base is None:
            continue
        kept = set(doc_links['targets'](at_base(path.as_posix()) or ''))
    for target, linked in doc_links['links'](path):
        if target not in kept and not linked.exists():
            problems.append(f'{path}: link to {target} does not resolve')

# The README links a design or the requirements by its living document, which holds what
# is decided, or by its folder, design/ or requirements/, not by a decision.
for target in re.findall(r'\]\(((?:design|requirements)/[^)\s#]*)', (root / 'README.md').read_text()):
    if not LIVING.fullmatch(target) and target not in ('design/', 'requirements/'):
        problems.append(f'README.md: links {target}, not a living document such as design/<area>.md or design/')

# Each platform in the README's table links its folder of samples, samples/<platform>, which
# holds at least one sample, samples/<platform>/<transport>. The table runs from its header to
# the next line that is not a row.
table = re.search(r'^\| Platform \| Start here \|\n\|[-|]+\|\n((?:\|.*\n)+)',
                  (root / 'README.md').read_text(), re.M)
if not table:
    problems.append('README.md: no platform table, headed "| Platform | Start here |"')
for row in table.group(1).splitlines() if table else []:
    folder = re.search(r'\]\((samples/[^/)#]+)/?\)', row)
    if not folder or not any(sample.is_dir() for sample in (root / folder.group(1)).glob('*')):
        problems.append(f'README.md: the platform table row {row.split("|")[1].strip()} '
                        'links no folder of samples, samples/<platform>')

# Every sample has a README.md that says what it shows and how to run it. A sample is a
# directory under samples/ that holds a file and lies in no other that does, such as
# samples/linux/serial or samples/quickstart.
samples = root / 'samples'
holders = ({p.parent for p in samples.rglob('*') if p.is_file()} - {samples}) if samples.is_dir() else set()
for folder in sorted(holders):
    if not any(above in holders for above in folder.parents) and not (folder / 'README.md').is_file():
        problems.append(f'{folder.as_posix()}: a sample with no README.md, '
                        'which says what it shows and how to run it')

# The server and roles designs list the operator API's routes, and the webhooks design the
# events an endpoint can choose, so a route or an event added to the code is added to them.
openapi = root / 'server/iof-server/openapi.json'
if openapi.is_file():
    rows = [line for name in ('design/server.md', 'design/roles.md') if (root / name).is_file()
            for line in (root / name).read_text().splitlines() if line.startswith('|')]
    for route in json.loads(openapi.read_text())['paths']:
        # The path whole: not the start of a longer one.
        if not any(re.search(re.escape(route) + r'(?![\w/{}-])', row) for row in rows):
            problems.append(f'{openapi.as_posix()}: no table of design/server.md or '
                            f'design/roles.md has the route {route}')
webhooks = root / 'server/iof-server/src/webhooks.rs'
if webhooks.is_file():
    events = re.search(r'EVENT_TYPES: \[&str; \d+\] = \[(.*?)\];', webhooks.read_text(), re.S)
    design = root / 'design/webhooks.md'
    text = design.read_text() if design.is_file() else ''
    if not events:
        problems.append(f'{webhooks.as_posix()}: no EVENT_TYPES to compare design/webhooks.md with')
    for event in re.findall(r'"([^"]+)"', events.group(1)) if events else []:
        # `plugin` is written as the `plugin.<name>` it stands for.
        if not re.search(rf'^\| `{re.escape(event)}(`|\.<name>`) \|', text, re.M):
            problems.append(f'design/webhooks.md: no row for the event {event}, '
                            f'which {webhooks.as_posix()} offers')

# The server design's Configuration table names every key the server's configuration file
# takes, so an operator can write the file from it. A decision not yet written into the
# design holds the keys it adds. The server's tests keep config-keys.txt as the server
# reads them.
def configuration_keys(design):
    """The `code` words of the first column of the table under a Configuration heading."""
    section = re.search(r'^#+ Configuration *\n((?:(?!#).*\n?)*)', design, re.M)
    cells = [line.split('|')[1] for line in section.group(1).splitlines() if line.startswith('|')] if section else []
    return {key for cell in cells for key in re.findall(r'`([^`]+)`', cell)}


keys = root / 'server/iof-server/config-keys.txt'
if keys.is_file():
    design = root / 'design/server.md'
    designed = configuration_keys(design.read_text()) if design.is_file() else set()
    if not designed:
        problems.append('design/server.md: no table under a Configuration heading names a key')
    for path in sorted((root / 'design/server/decisions').glob('*.md')):
        text = path.read_text()
        status = STATUS.search(text)
        if not (status and status.group(1).startswith(('Rejected', 'Superseded'))):
            designed |= configuration_keys(text)
    for key in keys.read_text().split():
        if key not in designed:
            problems.append(f'{keys.as_posix()}: no Configuration table of design/server.md '
                            f'or a decision about it has the key {key}')

# Each guarantee docs/poor-links.md states names the tests that show it (IOF-282), so a
# test renamed or removed does not leave one shown by nothing.
guarantees = root / 'docs/poor-links.md'
if guarantees.exists():
    link_tests = root / 'tests/poor-link/device/tests/link.rs'
    tests = set(re.findall(r'#\[test\]\nfn (\w+)', link_tests.read_text())) if link_tests.exists() else set()
    table = re.search(r'^\| Guarantee \| Shown by \|\n\|[-|]+\|\n((?:\|.*\n)+)', guarantees.read_text(), re.M)
    if not table:
        problems.append(f'{guarantees}: no guarantee table, headed "| Guarantee | Shown by |"')
    for row in table.group(1).splitlines() if table else []:
        guarantee, shown = (cell.strip() for cell in row.split('|')[1:3])
        named = re.findall(r'`(\w+)`', shown)
        if not named:
            problems.append(f'{guarantees}: the guarantee "{guarantee}" names no test')
        for name in named:
            if name not in tests:
                problems.append(f'{guarantees}: the guarantee "{guarantee}" names `{name}`, '
                                f'which is no test in {link_tests}')

# A change to a design is an edit to its living document and, for a decision, a new file:
# nothing is copied to make a version, so two changes to one area don't take the same name.
decisions = []
for folder in ('design', 'requirements'):
    for path in sorted((root / folder).rglob('*')):
        name = path.relative_to(root).as_posix()
        if path.is_dir():
            continue
        if DECISION.fullmatch(name):
            decisions.append(path)
        elif not LIVING.fullmatch(name):
            problems.append(f'{name}: neither a living document, {folder}/<name>.md, '
                            f'nor a decision, {folder}/<name>/decisions/<date>-<topic>.md')

for path in decisions:
    name = path.relative_to(root).as_posix()
    named = NAME.fullmatch(path.name)
    try:
        dated = bool(named) and datetime.date.fromisoformat(named.group(1))
    except ValueError:
        dated = False
    if not dated:
        problems.append(f'{name}: not named by a date and a topic, such as 2026-12-10-plugin-install-from-url.md')
    status = STATUS.findall(path.read_text())
    if len(status) != 1 or not STATUSES.fullmatch(status[0]):
        problems.append(f'{name}: needs one Status row, "| Status | <status> |", of Proposed, Accepted, '
                        'Rejected or Superseded by a link to the decision that replaces it')


def without_status(text):
    return STATUS.sub('', text)


# A decision is frozen once Accepted: only its Status changes, as when a later decision
# supersedes it.
if base is None and os.environ.get('CI') and os.environ.get('IOF_DOCS_BASE') != '':
    problems.append('no base commit to compare the decisions with; CI checks every part rather than skip one')
elif base is None:
    unchecked = 'docs: no base commit, so edits to Accepted decisions and the links of decisions are not checked'
    print(unchecked)
    # So that the docs part's pass does not count for its next run (pass_not_kept in
    # scripts/checks/lib.sh).
    if os.environ.get('IOF_CHECK_NOT_KEPT'):
        with open(os.environ['IOF_CHECK_NOT_KEPT'], 'a') as not_kept:
            not_kept.write(unchecked + '\n')
else:
    listed = git('ls-tree', '-r', '-z', '--name-only', base, '--', 'design', 'requirements')
    if listed is None:
        problems.append(f'cannot read the decisions at the base commit {base}')
    for name in (listed or '').split('\0'):
        if not DECISION.fullmatch(name):
            continue
        before = at_base(name) or ''
        if STATUS.findall(before) != ['Accepted']:
            continue
        path = root / name
        if not path.exists():
            problems.append(f'{name}: an Accepted decision is removed; supersede it with a new one instead')
        elif without_status(path.read_text()) != without_status(before):
            problems.append(f'{name}: an Accepted decision is edited beyond its Status; '
                            'write a new decision that supersedes it instead')

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print(f'documents agree: {len(known)} requirements, {len(documents)} documents, {len(decisions)} decisions')
