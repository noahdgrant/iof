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
- A plugin action is a name in the `actions` field a plugin under server/plugins/ builds in its
  describe(), the plugin being named for its folder, comments and #[cfg(test)] items left out:
  `Vec::new()`, or `vec![...]` of items each `action("<name>", ...)`,
  `Action { name: "<name>"..., ... }` or `Action::new("<name>", ...)` followed by nothing but
  calls of its methods, such as `.on_a_flag()`. Any other way of making them, or a describe() that
  changes `.actions` after it builds them, it cannot read, and exits 2 naming the plugin.
- A plugin action is called with its name as a string. The web application reaches an action
  when a source file under web/src that is not a test gives it as a string: as the action of a
  call of the operation that runs plugin actions, /v1/plugins/{name}/actions/{action}, in a
  file that names the plugin as a string, or, when that call takes its action from a parameter
  of the exported function it is in, as that argument of a call of that function from a file
  that imports it: the rollout schedules pages call `act(project, csrf, "schedule-template-list", ...)`,
  which web/src/schedules/schedule.ts defines. Either call given its action any other way
  fails, naming its file and line. A file that names an action only in words, as the change
  log does, in a type, as schedule.ts does, or in a comparison or a state, does not call it.
- The web application's generic form reaches every action of every plugin, since each action
  describes its input, placement and result (IOF-393): it does when a call of the operation that
  runs them takes both the plugin and the action from a variable, in a file that calls the
  operation that lists them, GET /v1/plugin-actions, and names no plugin as a string, as
  web/src/plugin-actions/actions.ts does. Without that list in the same file, such a call fails
  as any other call given its action that way.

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
IMPORT = re.compile(r'''\bimport\s+(type\s+)?([^;"']*?)\s*from\s+["'](\.{1,2}/[^"']+)["']''')
BRACED = re.compile(r'\{([^}]*)\}')
EXPORT = re.compile(r'\bexport\s+(?:async\s+)?(?:function\s*\*?|const|let|var)\s+([A-Za-z_$][\w$]*)')
ACTIONS = re.compile(r'\bactions\b(\s*:)?')
DESCRIBE = re.compile(r'\bfn\s+describe\s*\(')
TESTS = re.compile(r'#\[cfg\(test\)\]')
# One item of `actions: vec![...]`: a helper that makes an action, or an action's own fields.
HELPER = re.compile(r'^action\(\s*"([^"\\]+)"')
STRUCT = re.compile(r'^Action\s*\{')
BUILT = re.compile(r'^Action::new\(\s*"([^"\\]+)"')
METHOD = re.compile(r'\s*\.\s*[a-z_][a-z0-9_]*\s*\(')
OWN_NAME = re.compile(r'^name\s*:\s*"([^"\\]+)"')
CLOSING = {'(': ')', '[': ']', '{': '}'}
# The path of the operation that runs a plugin's action.
ACT = '/v1/plugins/{name}/actions/{action}'
# The path of the operation that lists every action with what it takes, for the generic form.
LISTED = '/v1/plugin-actions'
# The plugin's name in a call's path parameters: a key of its own, given or by shorthand.
PLUGIN = re.compile(r'[{,]\s*name\b\s*(?::\s*("[^"\\]*"|[A-Za-z_$][\w$.]*))?\s*[,}]')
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


def closing(text, start):
    """Where the bracket that closes the one just before start is, skipping strings and
    comments, or len(text) when none does."""
    stack = [CLOSING[text[start - 1]]]
    at = start
    while at < len(text):
        char = text[at]
        if char == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                at += 2 if text[at] == '\\' else 1
        elif text.startswith('//', at):
            at = text.find('\n', at)
            if at < 0:
                return len(text)
        elif char in CLOSING:
            stack.append(CLOSING[char])
        elif char in ')]}':
            if char != stack.pop():
                return len(text)
            if not stack:
                return at
        at += 1
    return len(text)


def items(text):
    """The parts of text, the inside of a bracket, between its commas at the top level."""
    found = []
    at = begin = 0
    while at < len(text):
        char = text[at]
        if char == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                at += 2 if text[at] == '\\' else 1
        elif text.startswith('//', at):
            at = text.find('\n', at)
            if at < 0:
                break
        elif char in CLOSING:
            at = closing(text, at + 1)
        elif char == ',':
            found.append(text[begin:at])
            begin = at + 1
        at += 1
    found.append(text[begin:])
    return [item.strip() for item in found if item.strip()]


def action_name(item):
    """The name of the action one item of `actions: vec![...]` makes, or None."""
    helper = HELPER.match(item)
    if helper:
        return helper[1]
    built = BUILT.match(item)
    if built:
        # Action::new("<name>", ...) and then only calls of its methods.
        at = closing(item, len('Action::new(')) + 1
        while at < len(item.rstrip()):
            method = METHOD.match(item, at)
            if not method:
                return None
            at = closing(item, method.end()) + 1
        return built[1]
    struct = STRUCT.match(item)
    if not struct:
        return None
    names = [OWN_NAME.match(field) for field in items(item[struct.end():closing(item, struct.end())])]
    names = [name[1] for name in names if name]
    return names[0] if len(names) == 1 else None


def uncommented(text):
    """text with its // and /* */ comments, and the items #[cfg(test)] marks, made spaces, so
    each place keeps its offset."""
    out = list(text)

    def blank(begin, end):
        out[begin:end] = [char if char == '\n' else ' ' for char in text[begin:end]]

    at = 0
    while at < len(text):
        if text[at] == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                at += 2 if text[at] == '\\' else 1
        elif text.startswith('//', at):
            end = text.find('\n', at)
            end = len(text) if end < 0 else end
            blank(at, end)
            at = end
        elif text.startswith('/*', at):
            end = text.find('*/', at + 2)
            end = len(text) if end < 0 else end + 2
            blank(at, end)
            at = end
            continue
        at += 1
    text = ''.join(out)
    for test in TESTS.finditer(text):
        ends = [at for at in (text.find(';', test.end()), text.find('{', test.end())) if at >= 0]
        end = min(ends) if ends else len(text)
        if end < len(text) and text[end] == '{':
            end = closing(text, end + 1)
        blank(test.start(), end + 1)
        text = ''.join(out)
    return text


def unstrung(text):
    """text with the inside of each string literal made spaces, so each place keeps its offset
    and words in a description are not read as code."""
    out = list(text)
    at = 0
    while at < len(text):
        if text[at] == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                step = 2 if text[at] == '\\' else 1
                out[at:at + step] = [' '] * len(out[at:at + step])
                at += step
        at += 1
    return ''.join(out)


def describes(text):
    """The bodies of the describe() functions of text, a Rust source with no comments."""
    for function in DESCRIBE.finditer(text):
        body = text.find('{', function.end())
        if body >= 0:
            yield text[body + 1:closing(text, body + 1)]


def declared(plugin, body):
    """[action, ...] the `actions` field of body, a describe(), declares, or None when it has
    none, failing when it cannot name each action."""
    found = None
    code = unstrung(body)
    for field in ACTIONS.finditer(code):
        if code[:field.start()].rstrip().endswith('.'):
            fail(f'cannot read the actions of plugin {plugin}: describe() changes `.actions` after '
                 'it builds them; give them all in the `actions:` field')
        if not field[1]:
            # `actions` alone: a variable, or a field given by one, `Description { actions }`.
            if re.match(r'\s*[,}]', code[field.end():]):
                fail(f'cannot read the actions of plugin {plugin}: describe() gives them by a variable')
            continue
        rest = body[field.end():]
        empty = re.match(r'\s*(?:Vec::new\(\)|vec!\s*\[\s*\])', rest)
        listed = re.match(r'\s*vec!\s*\[', rest)
        if empty:
            names = []
        elif listed:
            start = field.end() + listed.end()
            names = [action_name(item) for item in items(body[start:closing(body, start)])]
            if None in names:
                fail(f'cannot read the actions of plugin {plugin}: each item of `actions: vec![...]` '
                     'must be action("<name>", ...), Action { name: "<name>"..., ... } or '
                     'Action::new("<name>", ...) and its methods')
        else:
            fail(f'cannot read the actions of plugin {plugin}: `actions:` must be Vec::new() or '
                 'vec![...] of action("<name>", ...), Action { name: "<name>"..., ... } and '
                 'Action::new("<name>", ...) with its methods')
        found = (found or []) + names
    return found


def plugin_actions(root):
    """{plugin: [action, ...]} of the plugins under server/plugins/, from their describe()."""
    folder = os.path.join(root, 'server/plugins')
    found = {}
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        source = os.path.join(folder, name, 'src')
        if not os.path.isdir(source):
            continue
        actions = None
        described = False
        for directory, _, files in sorted(os.walk(source)):
            for file in sorted(files):
                if file.endswith('.rs'):
                    with open(os.path.join(directory, file), encoding='utf-8') as handle:
                        text = uncommented(handle.read())
                    for body in describes(text):
                        described = True
                        each = declared(name, body)
                        if each is not None:
                            actions = (actions or []) + each
        if actions is None and described:
            fail(f'cannot read the actions of plugin {name}: describe() has no `actions:` field')
        found[name] = actions or []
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


def imports(path, text, sources):
    """{source: {name: local name}} of the sources the file at path imports by a relative path,
    with the values it imports from each and the names it gives them, types left out."""
    found = {}
    for types, clause, target in IMPORT.findall(text):
        braced = BRACED.search(clause)
        names = braced[1] if braced and not types else ''
        joined = os.path.normpath(os.path.join(os.path.dirname(path), target))
        for candidate in (joined, joined + '.ts', joined + '.tsx', joined + '/index.ts'):
            if candidate in sources:
                found.setdefault(candidate, {})
                for name in names.split(','):
                    words = name.split()
                    if words and words[0] != 'type':
                        found[candidate][words[0]] = words[-1]
                break
    return found


def calls(text, name):
    """(offset, arguments) of each call of the function name in text, its arguments split at
    their commas."""
    for call in re.finditer(r'(?<![\w$.])' + re.escape(name) + r'\s*(?:<[^()]*>)?\s*\(', text):
        yield call.start(), items(text[call.end():closing(text, call.end())])


def line(text, offset):
    return text.count('\n', 0, offset) + 1


def given_actions(sources):
    """{file: {action}} of the actions a call of /v1/plugins/{name}/actions/{action} in that
    file is given as a string, in it or through the exported function of that file that makes
    it, [problem] of each such call whose action is not a string, and [(file, problem)] of each
    call that takes both the plugin and the action from a variable, as a generic form does."""
    importing = {path: imports(path, text, sources) for path, text in sources.items()}
    acting = re.compile(r'\.POST\s*\(\s*"' + re.escape(ACT) + '"')
    found = {}
    problems = []
    generic = []
    for path, text in sources.items():
        for call in acting.finditer(text):
            given = text[call.end():closing(text, text.index('(', call.start()) + 1)]
            value = re.search(r'\baction\b\s*(?::\s*("[^"\\]*"|[A-Za-z_$][\w$]*))?', given)
            name = value and (value[1] or 'action')
            if name and name.startswith('"'):
                found.setdefault(path, set()).add(name[1:-1])
                continue
            plugin = PLUGIN.search(given)
            if name and plugin and not (plugin[1] or '').startswith('"'):
                generic.append((path, f'web/src/{path}:{line(text, call.start())}: the plugin and the '
                                f'action of {ACT} are in variables, and this file does not call '
                                f'GET {LISTED} to take them from: pass the action as a string'))
                continue
            # The action is a parameter of the exported function the call is in: its callers give it.
            exports = [export for export in EXPORT.finditer(text) if export.start() < call.start()]
            index = None
            if exports and name:
                opening = text.index('(', exports[-1].end())
                parameters = [re.match(r'[A-Za-z_$][\w$]*', each) for each in
                              items(text[opening + 1:closing(text, opening + 1)])]
                parameters = [each[0] if each else None for each in parameters]
                index = parameters.index(name) if name in parameters else None
            if index is None:
                problems.append(f'web/src/{path}:{line(text, call.start())}: the action of {ACT} is in a '
                                'variable: pass the action as a string')
                continue
            wrapper = exports[-1][1]
            for other, imported in importing.items():
                local = imported.get(path, {}).get(wrapper)
                for offset, arguments in calls(sources[other], local) if local else ():
                    argument = arguments[index] if index < len(arguments) else ''
                    literal = re.fullmatch(r'"([^"\\]*)"', argument)
                    if literal:
                        found.setdefault(path, set()).add(literal[1])
                    else:
                        problems.append(f'web/src/{other}:{line(sources[other], offset)}: {local} is called '
                                        'with the action in a variable: pass the action as a string')
    return found, problems, generic


def reached(root):
    """The operations and plugin actions the web application calls, as list entries, and
    [problem] of each call of a plugin action it cannot read."""
    sources = web_sources(root)
    found = set()
    known = operations(root)
    for text in sources.values():
        for method, path in CALL.findall(text):
            if (method, path) in known:
                found.add(f'operation {known[(method, path)]}')
    given, problems, generic = given_actions(sources)
    every = plugin_actions(root)
    for path, problem in generic:
        lists = ('GET', LISTED) in CALL.findall(sources[path])
        if lists and not set(STRING.findall(sources[path])) & set(every):
            for plugin, actions in every.items():
                found.update(f'action {plugin}/{action}' for action in actions)
        else:
            problems.append(problem)
    for plugin, actions in every.items():
        for path, names in given.items():
            if plugin in STRING.findall(sources[path]):
                found.update(f'action {plugin}/{action}' for action in names & set(actions))
    return found, problems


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
    calls, problems = reached(root)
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
            if not covered:
                problems.append(f'{where}: plugin {plugin} has no actions: the entry excuses nothing')
            elif covered <= calls:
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
