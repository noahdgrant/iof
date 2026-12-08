#!/usr/bin/env python3
"""Downloads a file whose SHA-256 is known, such as a tool the site is built with.

Usage: fetch-pinned.py <url> <sha256> <destination>

A destination that already has the checksum is left alone, with no request. A failure
that can pass (a dropped or refused connection, a timeout, 408, 429 or a 5xx) is tried
again, three tries in all, and each is said on stderr. IOF_FETCH_RETRY_WAIT sets the
seconds before the second try (5), doubled before each after. Any other failure, a wrong
checksum included, fails at once, and nothing is written to the destination.

Exits 0 with the file in place, 3 when it gave up on a failure that can pass, as with no
network, and 1 on any other failure.
"""
import hashlib
import http.client
import os
import pathlib
import socket
import sys
import time
import urllib.error
import urllib.request

TRIES = 3


def can_pass(error):
    """Whether the failure is one known to pass on its own."""
    if isinstance(error, urllib.error.HTTPError):
        return error.code in (408, 429) or error.code >= 500
    if isinstance(error, urllib.error.URLError):
        error = error.reason
    if isinstance(error, socket.gaierror):
        # No network gives EAI_AGAIN; a name that does not exist gives EAI_NONAME.
        return error.errno == socket.EAI_AGAIN
    return isinstance(error, (ConnectionError, TimeoutError, http.client.IncompleteRead))


def main(url, sha256, destination):
    destination = pathlib.Path(destination)
    if destination.exists() and hashlib.sha256(destination.read_bytes()).hexdigest() == sha256:
        return 0
    wait = float(os.environ.get('IOF_FETCH_RETRY_WAIT', '5'))
    for attempt in range(1, TRIES + 1):
        try:
            with urllib.request.urlopen(url, timeout=60) as response:
                content = response.read()
            break
        except (OSError, http.client.HTTPException) as error:
            print(f'fetch-pinned: try {attempt} of {TRIES} for {url} failed: {error}', file=sys.stderr)
            if not can_pass(error):
                return 1
            if attempt == TRIES:
                print(f'fetch-pinned: gave up after {TRIES} tries: {url}', file=sys.stderr)
                return 3
            time.sleep(wait)
            wait *= 2
    got = hashlib.sha256(content).hexdigest()
    if got != sha256:
        print(f'fetch-pinned: {url} has checksum {got}, not the pinned {sha256}', file=sys.stderr)
        return 1
    destination.parent.mkdir(parents=True, exist_ok=True)
    partial = destination.with_name(f'{destination.name}.{os.getpid()}')
    partial.write_bytes(content)
    partial.replace(destination)
    return 0


if __name__ == '__main__':
    if len(sys.argv) != 4:
        sys.exit('usage: fetch-pinned.py <url> <sha256> <destination>')
    sys.exit(main(*sys.argv[1:]))
