#!/usr/bin/env python3
"""Checks that the web UI and the documents name actions with one set of verbs (IOF-406).

Usage: check-verbs.py [--labels | --documents] [repository]

--labels reads only the web application, which the verbs part runs, and --documents only the
documents, which the docs part runs; with neither it reads both.

The verbs are the table in design/ui.md, "One set of verbs". A label may start with any verb
but one the table replaces, so this refuses:

- New, Change, Update and Start, which Create, Edit and the verbs of a state replace. A noun
  that starts with one of them, such as "Change log", is not a verb, and NOUNS names each.
- Remove of a thing with a name and a page of its own, such as "Remove the webhook", which
  Delete replaces, and Delete of what is put in a list and taken out of it, such as
  "Delete owner", which Remove replaces. A bare Remove or Delete, or one followed by a value
  it cannot read, such as `Remove ${name}`, it cannot tell alone, so it lets it be, but not
  beside the other in one control: a dialog titled "Delete the webhook" whose button says
  Remove, or a button that offers Delete and says Remove.

It reads, in the web application's sources under web/src that are not tests, each label a
person reads on a control: the values of offer=, aria-label=, title=, placeholder= and label=,
every string in them when they are an expression, a `label:` of an object, and the text of a
button, a ChangeButton or any other *Button, a menu item and a DialogTitle. The label= of a
form's field (FIELDS) it leaves out, as it names the value the field takes, not an action.

It reads, in the documents (each tracked Markdown file outside the records of their day, which
are the decisions, the changelog and the research), which hold the guides iof, the MCP server
and the web UI serve, each button it names: in bold after press, choose, pick, select or click,
or before "button", as "press **Create**", or capitalised between an article and "button", as
"the Create button". The BLE connector's example app has buttons of its own, so it leaves its
documents out of that. It reads each `iof` command written in code: one whose verb is a word
iof never has (NEVER), or one iof no longer has (OLD_COMMANDS), fails.

Exits 0 when every label and command is on the verbs, 1 naming each file, line and word that
is not.
"""
import os
import re
import subprocess
import sys

REPLACED = {
    'New': 'Create',
    'Change': 'Edit',
    'Update': "Edit, or Upgrade for a plugin's newer release,",
    'Start': 'Turn on or Resume',
}
# Labels that start with a replaced word used as a noun.
NOUNS = ('Change log',)
# What has a name and a page of its own, which Delete gets rid of.
THINGS = (
    'flag', 'flag template', 'template', 'group', 'schedule template', 'schedule', 'webhook',
    'decision hook', 'hook', 'plugin', 'device', 'device field', 'flag field', 'field', 'role',
    'team', 'project', 'API key', 'key',
)
# What is put in a list and taken out of it, which Remove takes out.
MEMBERS = (
    'owner', 'step', 'condition', 'choice', 'member', 'publisher', 'standing exclusion',
    'exclusion', 'group setting', 'firmware', 'hardware revision', 'attachment',
)
ARTICLE = r'(?:(?:the|a|an|this)\s+)?'
# A thing named alone: the end of the label, a value put in it, punctuation or a word that is
# not another noun, so "Remove a group's devices", "Remove flag owner" and "Remove device
# fields" name what a list holds.
ALONE = r'(?=\s*$|\s*[,.:;(]|\s+\$\{|\s+(?:from|for|of|in|on|and|with|now)\b)'
WRONG_REMOVE = re.compile(r'^Remove\s+' + ARTICLE + r'(' + '|'.join(sorted(THINGS, key=len, reverse=True)) + r')' + ALONE)
# What a list holds that starts with the name of a thing, as a template's group setting does.
RIGHT_REMOVE = re.compile(r'^Remove\s+' + ARTICLE + r'(' + '|'.join(MEMBERS) + r')\b')
WRONG_DELETE = re.compile(r'^Delete\s+' + ARTICLE + r'(' + '|'.join(sorted(MEMBERS, key=len, reverse=True)) + r')s?\b')

# A command named with a word that is never a verb of iof's, whatever the noun.
NEVER = ('new', 'update', 'change', 'start')
# iof's commands that the verbs replaced, which a document no longer names, where the word is
# a verb of another command, as `remove` and `set` are.
OLD_COMMANDS = (
    'iof flag new',
    'iof field new',
    'iof field remove',
    'iof template new',
    'iof template set',
    'iof template remove',
    'iof group new',
    'iof device remove',
    'iof key new',
    'iof role new',
    'iof role set',
    'iof role remove',
    'iof team new',
    'iof team remove',
    'iof webhook new',
    'iof webhook set',
    'iof webhook remove',
    'iof decision-hook new',
    'iof decision-hook set',
    'iof decision-hook remove',
    'iof plugin update',
    'iof plugin remove',
    'iof schedule template remove',
    'iof project new',
)

SOURCE = re.compile(r'\.(ts|tsx)$')
TEST = re.compile(r'\.test\.(ts|tsx)$')
ATTRIBUTE = re.compile(r'(?<![\w-])(label|offer|aria-label|title|placeholder)=')
# The components whose label= names a form's field, which is no button: it says what value
# the field takes, as "Device ID" does, not what pressing it does.
FIELDS = ('Labelled', 'Checked', 'Choice')
OPENING = re.compile(r'<([A-Za-z][\w.]*)\b')
PROPERTY = re.compile(r'(?<![\w-])label:\s*(?=["`])')
BUTTON = re.compile(r'<(button|Button|[A-Z]\w*Button|DropdownMenuItem|DialogTitle)\b')
LITERAL = re.compile(r'"((?:[^"\\]|\\.)*)"|`((?:[^`\\]|\\.)*)`')
# The records of their day, which keep the words they had.
RECORDS = re.compile(r'(^|/)(decisions/|research/|CHANGELOG\.md$)')
# The documents of programs with buttons of their own, such as the BLE connector's example app.
OWN_BUTTONS = re.compile(r'^connectors/ble-android/')
# A button a document names: in bold after press, choose and the like or before "button", or
# capitalised between an article and "button", as "an Update button".
NAMED = (
    re.compile(r'\b(?:[Pp]ress|[Cc]lick|[Cc]hoose|[Pp]ick|[Ss]elect)(?:es|s|ing)?\s+\*\*([^*\n]+)\*\*'),
    re.compile(r'\*\*([^*\n]+)\*\*\s+button'),
    re.compile(r'\b(?:[Tt]he|[Aa]n?|[Ii]ts)\s+([A-Z][a-z]+(?: [a-z]+){0,3}?)\s+button'),
)
CODE = re.compile(r'`([^`\n]+)`')


def wrong(label):
    """Why a label is not on the verbs, or None."""
    label = label.strip()
    if any(label.startswith(noun) for noun in NOUNS):
        return None
    word = re.match(r'[A-Za-z]+', label)
    if not word:
        return None
    if word.group(0) in REPLACED:
        return f'"{word.group(0)}", which {REPLACED[word.group(0)]} replaces'
    if (match := WRONG_REMOVE.match(label)) and not RIGHT_REMOVE.match(label):
        return f'"Remove" of {match.group(1)}, which has a page of its own: say Delete'
    if match := WRONG_DELETE.match(label):
        return f'"Delete" of {match.group(1)}, which a list holds: say Remove'
    return None


def leading(literal, backtick):
    """The words a literal starts with, up to the first value a template puts in it."""
    return literal.split('${', 1)[0] if backtick else literal


def closing(text, at, opening, close):
    """The index just past the bracket that closes the one at `at`, quotes skipped."""
    depth = 0
    i = at
    while i < len(text):
        char = text[i]
        if char in '"\'`':
            end = i + 1
            while end < len(text) and text[end] != char:
                end += 2 if text[end] == '\\' else 1
            i = end + 1
            continue
        if char == opening:
            depth += 1
        elif char == close:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


def labels(text):
    """(offset, label) for each label of a source file."""
    for match in ATTRIBUTE.finditer(text):
        at = match.end()
        if match.group(1) == 'label' and in_tag(text, match.start()) in FIELDS:
            continue
        if at < len(text) and text[at] == '"':
            end = text.find('"', at + 1)
            yield at, text[at + 1:end]
        elif at < len(text) and text[at] == '{':
            inside = text[at:closing(text, at, '{', '}')]
            for literal in LITERAL.finditer(inside):
                backtick = literal.group(2) is not None
                yield at + literal.start(), leading(literal.group(2) if backtick else literal.group(1), backtick)
    for match in PROPERTY.finditer(text):
        literal = LITERAL.match(text, match.end())
        if literal:
            backtick = literal.group(2) is not None
            yield match.end(), leading(literal.group(2) if backtick else literal.group(1), backtick)
    for match in BUTTON.finditer(text):
        end = tag_end(text, match.end())
        if end is None or text[end - 2] == '/':
            continue
        words = re.match(r'[^<{]*', text[end:]).group(0)
        if words.strip():
            yield end, words


def in_tag(text, at):
    """The name of the tag the attribute at `at` is in, as far as the last opening before it."""
    opened = None
    for opening in OPENING.finditer(text, max(0, at - 2000), at):
        opened = opening.group(1)
    return opened


def tag_end(text, at):
    """The index just past the `>` that ends the opening tag `at` is in, braces skipped."""
    i = at
    while i < len(text):
        char = text[i]
        if char == '{':
            i = closing(text, i, '{', '}')
            continue
        if char in '"\'':
            end = text.find(char, i + 1)
            i = end + 1
            continue
        if char == '>':
            return i + 1
        i += 1
    return None


TAG = re.compile(r'<([A-Za-z][\w.]*)\b')
OWN = re.compile(r'(?<![\w-])(?:label|offer|title)=(?:"([^"]*)"|\{`([^`$]*)|\{"([^"]*)")')


def mixed(text):
    """The offset of each control whose labels start, one with Remove and one with Delete."""
    for match in TAG.finditer(text):
        end = tag_end(text, match.end())
        if end is None:
            continue
        words = [next(group for group in found.groups() if group is not None) for found in OWN.finditer(text, match.end(), end)]
        if BUTTON.match(text, match.start()) and text[end - 2] != '/':
            words.append(re.match(r'[^<{]*', text[end:]).group(0))
        first = {re.match(r'\s*([A-Za-z]*)', word).group(1) for word in words}
        if {'Remove', 'Delete'} <= first:
            yield match.start()


def line_of(text, at):
    return text.count('\n', 0, at) + 1


def sources(root):
    base = os.path.join(root, 'web', 'src')
    for directory, _, names in os.walk(base):
        for name in sorted(names):
            if SOURCE.search(name) and not TEST.search(name):
                path = os.path.join(directory, name)
                yield os.path.relpath(path, root)


def documents(root):
    """Each tracked Markdown file but the records of their day."""
    try:
        listed = subprocess.run(
            ['git', '-C', root, 'ls-files', '--cached', '--others', '--exclude-standard', '*.md'],
            check=True, capture_output=True, text=True,
        ).stdout.split()
    except (OSError, subprocess.CalledProcessError):
        listed = [
            os.path.relpath(os.path.join(directory, name), root)
            for directory, _, names in os.walk(root) if '.git' not in directory
            for name in names if name.endswith('.md')
        ]
    return sorted(path for path in listed if not RECORDS.search(path) and os.path.isfile(os.path.join(root, path)))


def old_command(code):
    """The old command a piece of code names, or None."""
    words = code.split()
    for at in range(len(words)):
        if words[at] != 'iof':
            continue
        # iof's own options, which come before the command: --project and --server take a value.
        rest = words[at + 1:]
        while rest and rest[0].startswith('-'):
            rest = rest[2:] if rest[0] in ('--project', '--server') else rest[1:]
        if len(rest) > 1 and re.fullmatch(r'[a-z][a-z-]*', rest[0]) and rest[1] in NEVER:
            return f'iof {rest[0]} {rest[1]}'
        for command in OLD_COMMANDS:
            parts = command.split()[1:]
            if rest[:len(parts)] == parts:
                return command
    return None


def main():
    args = sys.argv[1:]
    only = args.pop(0) if args and args[0] in ('--labels', '--documents') else None
    root = args[0] if args else '.'
    found = []
    for path in sources(root) if only != '--documents' else ():
        with open(os.path.join(root, path), encoding='utf-8') as source:
            text = source.read()
        for at, label in labels(text):
            if why := wrong(label):
                found.append(f'{path}:{line_of(text, at)}: "{label.strip()}" starts with {why}')
        for at in mixed(text):
            found.append(f'{path}:{line_of(text, at)}: one control says both Remove and Delete')
    for path in documents(root) if only != '--labels' else ():
        with open(os.path.join(root, path), encoding='utf-8') as document:
            lines = document.read().split('\n')
        fenced = False
        for number, line in enumerate(lines, 1):
            if line.lstrip().startswith('```'):
                fenced = not fenced
                continue
            if fenced:
                if command := old_command(line):
                    found.append(f'{path}:{number}: `{command}` is a command iof no longer has')
                continue
            for code in CODE.findall(line):
                if command := old_command(code):
                    found.append(f'{path}:{number}: `{command}` is a command iof no longer has')
            if OWN_BUTTONS.search(path):
                continue
            prose = CODE.sub('', line)
            for named in NAMED:
                for button in named.findall(prose):
                    if why := wrong(button):
                        found.append(f'{path}:{number}: the button "{button.strip()}" starts with {why}')
    if found:
        sys.stderr.write('check-verbs: these are not on the verbs of design/ui.md, "One set of verbs":\n')
        for each in found:
            sys.stderr.write(f'  {each}\n')
        return 1
    print('check-verbs: every label and command is on the verbs')
    return 0


if __name__ == '__main__':
    sys.exit(main())
