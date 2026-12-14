#!/usr/bin/env bash
# Tests scripts/fetch-pinned.py, which downloads the site's pinned tools, against a server
# on this machine, with the network call stood in for where a server cannot cause the
# failure (a timeout, a name that does not resolve): a failure that can pass, and a 404, is
# tried again, any other fails at once, a second URL is asked before any wait, a server's
# Retry-After is kept to, and a file that does not match its checksum is never left behind.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
IOF_FETCH_RETRY_WAIT=0 python3 - <<'PY'
import email.utils, hashlib, http.server, pathlib, socket, subprocess, sys, tempfile, threading, time

# The statuses each path answers, in turn; the last one repeats. A status in a pair comes
# with what its Retry-After says, where a number under zero is a date that many seconds away.
ANSWERS = {'/ok': [200], '/busy-once': [503, 200], '/limited-once': [429, 200], '/slow-once': [408, 200],
           '/cut-once': ['cut', 200], '/dropped-once': ['drop', 200], '/gone': [404], '/down': [500],
           '/gone-once': [404, 200], '/limited-long': [429] * 7 + [200], '/limited': [429], '/busy': [503],
           '/forbidden': [403], '/tampered': ['tampered'], '/tampered-too': ['tampered'], '/wait-two': [(429, 2), 200],
           '/wait-until': [(429, -3), 200], '/wait-an-hour': [(429, 3600), 200]}
asked = {}

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        asked[self.path] = asked.get(self.path, 0) + 1
        answers = ANSWERS[self.path]
        status = answers[min(asked[self.path], len(answers)) - 1]
        if status == 'drop':
            self.close_connection = True
            return
        status, after = status if isinstance(status, tuple) else (status, None)
        self.send_response(status if isinstance(status, int) else 200)
        self.send_header('Content-Length', '4')
        if after is not None:
            self.send_header('Retry-After', str(after) if after > 0 else email.utils.formatdate(time.time() - after, usegmt=True))
        self.end_headers()
        self.wfile.write({'cut': b'to', 'tampered': b'loot'}.get(status, b'tool'))
    def log_message(self, *args):
        pass

server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with socket.socket() as unused:
    unused.bind(('127.0.0.1', 0))
    closed = unused.getsockname()[1]
good = hashlib.sha256(b'tool').hexdigest()
temporary = tempfile.TemporaryDirectory()  # removed when this program ends, however it ends
work = pathlib.Path(temporary.name)
failures = []

# path is one path, or several of the same file with the requests each gets. at_least is the
# seconds the fetch has to take.
def case(name, path, code, requests, content, sha=good, port=server.server_port, said='', at_least=0):
    dest = work / name / 'file'
    paths = [path] if isinstance(path, str) else path
    urls = [f'http://127.0.0.1:{port}{each}' for each in paths]
    began = time.monotonic()
    done = subprocess.run([sys.executable, 'scripts/fetch-pinned.py', urls[0], sha, str(dest), *urls[1:]],
                          capture_output=True, text=True, timeout=60)
    took = time.monotonic() - began
    counts = [asked.get(each, 0) for each in paths]
    got = (done.returncode, counts[0] if isinstance(path, str) else counts, dest.read_bytes() if dest.exists() else None)
    if got != (code, requests, content) or said not in done.stderr or took < at_least:
        failures.append(f'{name}: want {(code, requests, content)} saying {said!r} after {at_least}s or more, '
                        f'got {got} after {took:.1f}s\n{done.stderr}')
    asked.clear()

case('downloads', '/ok', 0, 1, b'tool')
case('server-busy', '/busy-once', 0, 2, b'tool', said='503')
case('rate-limited', '/limited-once', 0, 2, b'tool', said='429')
case('request-timeout', '/slow-once', 0, 2, b'tool', said='408')
case('cut-short', '/cut-once', 0, 2, b'tool', said='try 1 of 3')
case('connection-dropped', '/dropped-once', 0, 2, b'tool', said='try 1 of 3')
case('not-found-once', '/gone-once', 0, 2, b'tool', said='404')
case('not-found', '/gone', 1, 3, None, said='404')
case('forbidden', '/forbidden', 1, 1, None, said='403')
case('limited-for-minutes', '/limited-long', 0, 8, b'tool', said='try 7 of 8')
case('stays-limited', '/limited', 3, 8, None, said='gave up after 8 tries')
case('retry-after-seconds', '/wait-two', 0, 2, b'tool', at_least=2)
case('retry-after-date', '/wait-until', 0, 2, b'tool', at_least=1.5)
case('retry-after-too-long', '/wait-an-hour', 3, 1, None, said='gave up: waiting')
case('stays-down', '/down', 3, 3, None, said='gave up after 3 tries')
case('refused', '/ok', 3, 0, None, port=closed, said='gave up after 3 tries')
case('wrong-checksum', '/ok', 1, 1, None, sha='0' * 64, said='checksum')

# With two places to get it from, the second is asked before any wait.
case('first-limited', ['/limited', '/ok'], 0, [1, 1], b'tool')
case('first-asks-for-an-hour', ['/wait-an-hour', '/ok'], 0, [1, 1], b'tool')
case('first-not-found', ['/gone', '/ok'], 0, [1, 1], b'tool')
case('first-tampered', ['/tampered', '/ok'], 0, [1, 1], b'tool', said='checksum')
case('second-unused', ['/ok', '/limited'], 0, [1, 0], b'tool')
case('both-limited', ['/limited', '/limited-long'], 0, [8, 8], b'tool')
case('both-tampered', ['/tampered', '/tampered-too'], 1, [1, 1], None, said='checksum')
case('one-limited-one-forbidden', ['/forbidden', '/busy'], 3, [1, 8], None)

# A file already there with the right checksum is not downloaded again.
(work / 'cached').mkdir()
(work / 'cached' / 'file').write_bytes(b'tool')
case('cached', '/ok', 0, 0, b'tool')

# Runs the script with every request raising the error given, as the network would.
FAILING = """
import runpy, socket, ssl, sys, urllib.error, urllib.request
error = eval(sys.argv.pop(1))
def urlopen(*args, **kwargs):
    raise error
urllib.request.urlopen = urlopen
runpy.run_path('scripts/fetch-pinned.py', run_name='__main__')
"""

def raising(name, error, code, tries):
    dest = work / name / 'file'
    done = subprocess.run([sys.executable, '-c', FAILING, error, 'http://tools.invalid/tool', good, str(dest)],
                          capture_output=True, text=True, timeout=60)
    got = (done.returncode, done.stderr.count(' for http'), dest.exists())
    if got != (code, tries, False):
        failures.append(f'{name}: want {(code, tries, False)}, got {got}\n{done.stderr}')

raising('read-timed-out', "TimeoutError('timed out')", 3, 3)
raising('connect-timed-out', "urllib.error.URLError(TimeoutError('timed out'))", 3, 3)
raising('no-network', "urllib.error.URLError(socket.gaierror(socket.EAI_AGAIN, 'try again'))", 3, 3)
raising('no-such-host', "urllib.error.URLError(socket.gaierror(socket.EAI_NONAME, 'not known'))", 1, 1)
raising('unclassified', "urllib.error.URLError(ssl.SSLCertVerificationError('bad certificate'))", 1, 1)

# On a clock that only its own waits move, a server that asks for 100 seconds each time is
# left after the five minutes in all, though it has tries left.
FAKE_CLOCK = """
import email.message, runpy, sys, time, urllib.error, urllib.request
now, waits = 0.0, []
def sleep(seconds):
    global now
    now += seconds
    if seconds:
        waits.append(round(seconds))
def urlopen(url, **kwargs):
    headers = email.message.Message()
    headers['Retry-After'] = '100'
    raise urllib.error.HTTPError(url, 429, 'Too Many Requests', headers, None)
time.sleep, time.monotonic, urllib.request.urlopen = sleep, lambda: now, urlopen
try:
    runpy.run_path('scripts/fetch-pinned.py', run_name='__main__')
finally:
    print(waits)
"""
done = subprocess.run([sys.executable, '-c', FAKE_CLOCK, 'http://tools.invalid/tool', good, str(work / 'clock')],
                      capture_output=True, text=True, timeout=60)
if (done.returncode, done.stdout.strip()) != (3, '[100, 100, 100]') or 'gave up: waiting 100s more' not in done.stderr:
    failures.append(f'five-minutes-in-all: want exit 3 after waits [100, 100, 100], got {done.returncode} '
                    f'after {done.stdout}\n{done.stderr}')

if failures:
    print('\n'.join(failures), file=sys.stderr)
    sys.exit(1)
print('fetch-pinned: every case passes')
PY
