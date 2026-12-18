#!/usr/bin/env python3
"""Checks that the web UI reaches every operator action (IOF-59, IOF-230).

Usage: check-ui-reach.py [repository]

It fails naming each operation of the operator API and each action of a plugin shipped with
the server that the web application does not call and that its list of exceptions,
scripts/checks/ui-reach/unreached.txt, does not name, and each entry of the list that names
something the web application calls, or nothing, or that gives no reason. So the list only
shrinks.

- An operation is one method and path of server/iof-server/openapi.json. The web application
  reaches it when a source file under web/src that is not a test calls that method with that
  path as a string, as `operator(project).GET("/v1/flags", ...)` does.
- A plugin action is a name in the `actions` a plugin under server/plugins/ declares in its
  describe(), the plugin being named for its folder. The web application reaches it when a
  source file under web/src that is not a test names the action as a string and either calls
  the operation that runs plugin actions, /v1/plugins/{name}/actions/{action}, and names the
  plugin as a string, or imports a file that does: the rollout schedules pages call
  `act(project, csrf, "preset-list", ...)`, which web/src/schedules/schedule.ts defines. A
  file that names an action only to put it in words, as the change log does, does not call it.

Each line of the list is one entry, `<what>: <reason>`, where <what> is one of
  operation <operationId>   an operation, by its operationId in openapi.json
  action <plugin>/<action>  one action of a plugin
  plugin <plugin>           every action of a plugin, such as one only the tests install
in byte order, and # starts a comment line. Exits 0 when all is reached or listed, 1 when not, and 2 when it
cannot read what it checks.
"""
import json
import os
import re
import sys

METHODS = ('get', 'put', 'post', 'patch', 'delete')
LIST = 'scripts/checks/ui-reach/unreached.txt'
SOURCE = re.compile(r'\.(ts|tsx)$')
TEST = re.compile(r'\.test\.(ts|tsx)$')
CALL = re.compile(r'\.(GET|PUT|POST|PATCH|DELETE)\(\s*"(/[^"]*)"')
STRING = re.compile(r'"([^"\\]*)"')
IMPORT = re.compile(r'''\bfrom\s+["'](\.{1,2}/[^"']+)["']''')
ACTIONS = re.compile(r'\bactions\s*:\s*vec!\s*\[')
# An action's name: the first argument of a helper that makes one, or a `name:` field.
ACTION_NAME = re.compile(r'(?:\baction\(\s*|\bname\s*:\s*)"([^"\\]+)"')
# The path of the operation that runs a plugin's action.
ACT = '/v1/plugins/{name}/actions/{action}'
ENTRY = re.compile(r'^(operation|action|plugin) (\S+?)(?::\s*(.*))?$')


def fail(message):
    sys.stderr.write(f'check-ui-reach: {message}\n')
    raise SystemExit(2)


def operations(root):
    """{(METHOD, path): operationId} of the operator API's document."""
    try:
        with open(os.path.join(root, 'server/iof-server/openapi.json'), encoding='utf-8') as file:
            document = json.load(file)
    except (OSError, ValueError) as error:
        fail(f'cannot read server/iof-server/openapi.json: {error}')
    found = {}
    for path, item in document.get('paths', {}).items():
        for method, operation in item.items():
            if method in METHODS:
                found[(method.upper(), path)] = operation.get('operationId') or f'{method.upper()} {path}'
    return found


def bracketed(text, start):
    """The text from start, just past an opening bracket, to the bracket that closes it."""
    depth = 1
    for at in range(start, len(text)):
        if text[at] == '[':
            depth += 1
        elif text[at] == ']':
            depth -= 1
            if depth == 0:
                return text[start:at]
    return text[start:]


def plugin_actions(root):
    """{plugin: [action, ...]} of the plugins under server/plugins/, from their describe()."""
    folder = os.path.join(root, 'server/plugins')
    found = {}
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        source = os.path.join(folder, name, 'src')
        if not os.path.isdir(source):
            continue
        actions = []
        for directory, _, files in sorted(os.walk(source)):
            for file in sorted(files):
                if file.endswith('.rs'):
                    with open(os.path.join(directory, file), encoding='utf-8') as handle:
                        text = handle.read()
                    for start in ACTIONS.finditer(text):
                        actions += ACTION_NAME.findall(bracketed(text, start.end()))
        found[name] = actions
    return found


def web_sources(root):
    """{path from web/src: text} of the web application's sources that are not tests."""
    base = os.path.join(root, 'web/src')
    found = {}
    for directory, _, files in os.walk(base):
        for file in files:
            if SOURCE.search(file) and not TEST.search(file):
                path = os.path.join(directory, file)
                with open(path, encoding='utf-8') as handle:
                    found[os.path.relpath(path, base)] = handle.read()
    return found


def imported(path, text, sources):
    """The sources the file at path imports by a relative path."""
    for target in IMPORT.findall(text):
        joined = os.path.normpath(os.path.join(os.path.dirname(path), target))
        for candidate in (joined, joined + '.ts', joined + '.tsx', joined + '/index.ts'):
            if candidate in sources:
                yield candidate
                break


def reached(root):
    """The operations and plugin actions the web application calls, as list entries."""
    sources = web_sources(root)
    found = set()
    known = operations(root)
    for text in sources.values():
        for method, path in CALL.findall(text):
            if (method, path) in known:
                found.add(f'operation {known[(method, path)]}')
    strings = {path: set(STRING.findall(text)) for path, text in sources.items()}
    for plugin, actions in plugin_actions(root).items():
        naming = {path for path, said in strings.items() if plugin in said and ACT in said}
        for path, text in sources.items():
            if path in naming or any(other in naming for other in imported(path, text, sources)):
                found.update(f'action {plugin}/{action}' for action in actions if action in strings[path])
    return found


def wanted(root):
    """Every operation and plugin action, as list entries, with the plugin of each action."""
    found = {f'operation {name}': None for name in operations(root).values()}
    for plugin, actions in plugin_actions(root).items():
        found.update({f'action {plugin}/{action}': plugin for action in actions})
    return found


def listed(root):
    """[(line number, entry, reason)] of the list of exceptions."""
    try:
        with open(os.path.join(root, LIST), encoding='utf-8') as file:
            lines = file.read().splitlines()
    except OSError as error:
        fail(f'cannot read {LIST}: {error}')
    found = []
    for number, line in enumerate(lines, 1):
        if not line.strip() or line.startswith('#'):
            continue
        match = ENTRY.match(line)
        if not match:
            found.append((number, line, None))
        else:
            found.append((number, f'{match[1]} {match[2]}', (match[3] or '').strip()))
    return found


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()
    every = wanted(root)
    plugins = set(plugin_actions(root))
    calls = reached(root)
    problems = []
    excused = set()
    entries = listed(root)
    for (_, before, _), (number, after, _) in zip(entries, entries[1:]):
        if after.encode() < before.encode():
            problems.append(f'{LIST}:{number}: "{after}" comes before "{before}": keep the list in byte order')
    for number, entry, reason in entries:
        where = f'{LIST}:{number}'
        if reason is None:
            problems.append(f'{where}: "{entry}" is not "operation <id>: <reason>", '
                            '"action <plugin>/<action>: <reason>" or "plugin <plugin>: <reason>"')
            continue
        if not reason:
            problems.append(f'{where}: {entry} gives no reason')
        if entry.startswith('plugin '):
            plugin = entry.split(' ', 1)[1]
            if plugin not in plugins:
                problems.append(f'{where}: there is no plugin {plugin} under server/plugins/')
                continue
            covered = {name for name, owner in every.items() if owner == plugin}
            if covered and covered <= calls:
                problems.append(f'{where}: the web UI calls every action of {plugin}: take it off the list')
            excused |= covered
        elif entry not in every:
            problems.append(f'{where}: there is no {entry}')
        elif entry in calls:
            problems.append(f'{where}: the web UI calls {entry}: take it off the list')
        else:
            excused.add(entry)
    for entry in sorted(set(every) - calls - excused):
        problems.append(f'the web UI does not call {entry}: call it from web/src, or add it to {LIST} '
                        'with the reason it does not')
    for problem in problems:
        print(problem)
    if problems:
        return 1
    print(f'check-ui-reach: the web UI reaches every operation and plugin action but the '
          f'{len(excused)} {LIST} names')
    return 0


if __name__ == '__main__':
    sys.exit(main())
