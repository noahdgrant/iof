#!/usr/bin/env bash
# Tests scripts/fetch-pinned.py, which downloads the site's pinned tools, against a server
# on this machine, with the network call stood in for where a server cannot cause the
# failure (a timeout, a name that does not resolve): a failure that can pass is tried again, any other fails at once, and a
# file that does not match its checksum is never left behind.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
IOF_FETCH_RETRY_WAIT=0 python3 - <<'PY'
import hashlib, http.server, pathlib, socket, subprocess, sys, tempfile, threading

# The statuses each path answers, in turn; the last one repeats.
ANSWERS = {'/ok': [200], '/busy-once': [503, 200], '/limited-once': [429, 200], '/slow-once': [408, 200],
           '/cut-once': ['cut', 200], '/dropped-once': ['drop', 200], '/gone': [404], '/down': [500]}
asked = {}

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        asked[self.path] = asked.get(self.path, 0) + 1
        answers = ANSWERS[self.path]
        status = answers[min(asked[self.path], len(answers)) - 1]
        if status == 'drop':
            self.close_connection = True
            return
        self.send_response(200 if status == 'cut' else status)
        self.send_header('Content-Length', '4')
        self.end_headers()
        self.wfile.write(b'to' if status == 'cut' else b'tool')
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

def case(name, path, code, requests, content, sha=good, port=server.server_port, said=''):
    dest = work / name / 'file'
    done = subprocess.run([sys.executable, 'scripts/fetch-pinned.py', f'http://127.0.0.1:{port}{path}', sha, str(dest)],
                          capture_output=True, text=True, timeout=60)
    got = (done.returncode, asked.get(path, 0), dest.read_bytes() if dest.exists() else None)
    if got != (code, requests, content) or said not in done.stderr:
        failures.append(f'{name}: want {(code, requests, content)} saying {said!r}, got {got}\n{done.stderr}')
    asked.clear()

case('downloads', '/ok', 0, 1, b'tool')
case('server-busy', '/busy-once', 0, 2, b'tool', said='503')
case('rate-limited', '/limited-once', 0, 2, b'tool', said='429')
case('request-timeout', '/slow-once', 0, 2, b'tool', said='408')
case('cut-short', '/cut-once', 0, 2, b'tool', said='try 1 of 3')
case('connection-dropped', '/dropped-once', 0, 2, b'tool', said='try 1 of 3')
case('not-found', '/gone', 1, 1, None, said='404')
case('stays-down', '/down', 3, 3, None, said='gave up after 3 tries')
case('refused', '/ok', 3, 0, None, port=closed, said='gave up after 3 tries')
case('wrong-checksum', '/ok', 1, 1, None, sha='0' * 64, said='checksum')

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
    got = (done.returncode, done.stderr.count(' of 3 for '), dest.exists())
    if got != (code, tries, False):
        failures.append(f'{name}: want {(code, tries, False)}, got {got}\n{done.stderr}')

raising('read-timed-out', "TimeoutError('timed out')", 3, 3)
raising('connect-timed-out', "urllib.error.URLError(TimeoutError('timed out'))", 3, 3)
raising('no-network', "urllib.error.URLError(socket.gaierror(socket.EAI_AGAIN, 'try again'))", 3, 3)
raising('no-such-host', "urllib.error.URLError(socket.gaierror(socket.EAI_NONAME, 'not known'))", 1, 1)
raising('unclassified', "urllib.error.URLError(ssl.SSLCertVerificationError('bad certificate'))", 1, 1)

if failures:
    print('\n'.join(failures), file=sys.stderr)
    sys.exit(1)
print('fetch-pinned: every case passes')
PY
