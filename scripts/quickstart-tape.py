#!/usr/bin/env python3
"""Writes what scripts/record-quickstart.sh records, from the quickstart's own commands.

Into the directory it is given:

    up.sh            the guide's command that starts IoF and the device
    setup.sh         a tmux screen: the device's log above, the guide's `iof` below
    quickstart.tape  the VHS tape: the guide's `iof` commands up to the device's report,
                     each followed by a wait for what the guide says the reader sees

The greeting and the report it waits for are those of the guide's own `guide-test: then`
markers, which scripts/test-quickstart.sh checks. It fails when the guide lacks any of
these, so a changed guide is never recorded as something else.

Usage: quickstart-tape.py <guide> <directory>
"""
import pathlib
import re
import shlex
import sys

# The report is long, and the recording shows only what the guide points at in it.
REPORT_LINES = """ | grep -E '"(name|pending|state)"'"""


def find(guide, what, pattern, text):
    """The first match of `pattern` in `text`, or an exit that says `what` is missing."""
    match = re.search(pattern, text, re.MULTILINE)
    if match is None:
        sys.exit(f'quickstart-tape: {guide} has no {what}')
    return match.group(1)


def screen(pattern):
    """A VHS wait for `pattern` to be on the screen."""
    return 'Wait+Screen /' + re.escape(pattern).replace('\\ ', ' ').replace('/', '\\/') + '/'


def tape(commands, greeting, state):
    """The VHS tape that types `commands`."""
    lines = [
        'Output "/work/quickstart.gif"',
        'Set Shell bash',
        'Set Width 900',
        'Set Height 520',
        'Set FontSize 16',
        'Set Padding 12',
        'Set Framerate 10',
        'Set TypingSpeed 45ms',
        'Set WaitTimeout 60s',
        'Hide',
        'Type `tmux attach -t recording`',
        'Enter',
        screen('── you'),
        'Sleep 1s',
        'Show',
        'Sleep 3s',
    ]
    for command in commands:
        new = re.fullmatch(r'iof flag create (\S+)', command)
        if command.startswith('iof device show '):
            command += REPORT_LINES
            wait, pause = screen(f'"state": "{state}"'), '5s'
        elif re.fullmatch(r'iof flag set \S+ on', command):
            # Long enough to read the new greeting, and for the report to reach IoF.
            wait, pause = screen(greeting), '3s'
        else:
            wait, pause = new and screen(f'"name": "{new.group(1)}"'), '1500ms'
        lines += [f'Type `{command}`', 'Sleep 500ms', 'Enter']
        lines += [wait] if wait else []
        lines += [f'Sleep {pause}']
    return '\n'.join(lines) + '\n'


def setup(follow, define):
    """The script that lays out the screen the tape records."""
    def send(pane, text):
        return [f'tmux send-keys -t recording:0.{pane} -l -- {shlex.quote(text)}',
                f'tmux send-keys -t recording:0.{pane} Enter']

    prompt = "cd /repo && PS1='$ ' && clear"
    return '\n'.join([
        'set -euo pipefail',
        "tmux -f /dev/null new-session -d -s recording -x 88 -y 26 'bash --norc'",
        'tmux set -t recording status off',
        'tmux set -t recording pane-border-status top',
        "tmux set -t recording pane-border-format ' #{pane_title} '",
        "tmux split-window -t recording -v -l 65% 'bash --norc'",
        "tmux select-pane -t recording:0.0 -T 'the device'",
        "tmux select-pane -t recording:0.1 -T 'you'",
        *send(0, prompt),
        *send(0, follow),
        *send(1, prompt),
        *send(1, define),
        *send(1, 'clear'),
    ]) + '\n'


def main(guide, directory):
    text = pathlib.Path(guide).read_text()
    # Every line of every ```sh block, and each block with the marker before it.
    blocks = re.findall(r'(?:^<!-- guide-test: ([^\n]+) -->\n)?^```sh\n(.*?)^```$', text,
                        re.MULTILINE | re.DOTALL)
    code = ''.join(block for _, block in blocks)
    up = find(guide, 'command that starts it (`... up ...`)', r'^(docker compose .* up .*)$', code)
    follow = find(guide, 'command that follows the log', r'^(.* logs --follow)$', code)
    define = find(guide, '`iof` function', r'^(iof\(\) .*)$', code)
    find(guide, 'command that turns a flag on', r'^(iof flag set \S+ on)$', code)
    find(guide, 'command that shows the device', r'^(iof device show .*)$', code)
    commands = []
    for command in re.findall(r'^iof .*$', code, re.MULTILINE):
        commands.append(command)
        if command.startswith('iof device show '):
            break
    markers = '\n'.join(marker for marker, _ in blocks)
    greeting = find(guide, 'expect_greeting marker on the block that turns the flag on',
                    r'expect_greeting "([^"]+)"',
                    '\n'.join(marker for marker, block in blocks
                              if re.search(r'^iof flag set \S+ on$', block, re.MULTILINE)))
    state = find(guide, 'expect_report marker', r'expect_report (\w+)', markers)

    out = pathlib.Path(directory)
    (out / 'up.sh').write_text(up + '\n')
    (out / 'setup.sh').write_text(setup(follow, define))
    (out / 'quickstart.tape').write_text(tape(commands, greeting, state))


if __name__ == '__main__':
    if len(sys.argv) != 3:
        sys.exit('usage: quickstart-tape.py <guide> <directory>')
    main(*sys.argv[1:])
