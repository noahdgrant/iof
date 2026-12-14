#!/usr/bin/env python3
"""Downloads a file whose SHA-256 is known, such as a tool the site is built with.

Usage: fetch-pinned.py <url> <sha256> <destination> [<another url of the same file>...]

A destination that already has the checksum is left alone, with no request. With more than
one URL, each is asked in turn until one gives a file with the checksum, and only then does
it wait before asking again. A server that says it is busy (429 or 503) is asked up to eight
times, long enough to outlast a limit of some minutes. Any other failure that can pass (a
dropped or refused connection, a timeout, 408 or another 5xx) gets three tries, and so does
a 404, which a server has answered for a pinned file that was there before and after. Each
failure is said on stderr. The wait is 5 seconds (IOF_FETCH_RETRY_WAIT), doubled for each try
up to a minute, or what the server's Retry-After asks when that is longer. It waits five
minutes in all at most, so that a step's own time limit is not what ends it. A URL that
fails in any other way, a wrong checksum included, is not asked again. Nothing is written to
the destination unless the checksum holds.

Exits 0 with the file in place, 3 when it gave up on a failure that can pass, as with no
network, and 1 on any other failure.
"""
import datetime
import email.utils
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
BUSY_TRIES = 8
LONGEST_WAIT = 60
LONGEST_IN_ALL = 300


class WrongChecksum(Exception):
    """The server gave another file than the pinned one."""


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


def tries_for(error):
    """How many times in all a URL that fails like this is asked."""
    status = error.code if isinstance(error, urllib.error.HTTPError) else None
    if status in (429, 503):
        return BUSY_TRIES
    return TRIES if status == 404 or can_pass(error) else 1


def retry_after(error):
    """The seconds the server asks to be left alone for, 0 when it does not say."""
    value = error.headers.get('Retry-After', '') if isinstance(error, urllib.error.HTTPError) else ''
    if value.strip().isdecimal():
        return int(value)
    try:
        until = email.utils.parsedate_to_datetime(value)
        return max(0, (until - datetime.datetime.now(datetime.timezone.utc)).total_seconds())
    except (TypeError, ValueError):
        return 0


def download(url, sha256):
    with urllib.request.urlopen(url, timeout=60) as response:
        content = response.read()
    got = hashlib.sha256(content).hexdigest()
    if got != sha256:
        raise WrongChecksum(f'it has checksum {got}, not the pinned {sha256}')
    return content


def fetch(urls, sha256):
    """The file's content, or the exit code."""
    first_wait = float(os.environ.get('IOF_FETCH_RETRY_WAIT', '5'))
    asked = dict.fromkeys(urls, 0)
    ready = dict.fromkeys(urls, 0.0)  # when each URL still worth asking may be asked
    waited, code = 0.0, 1
    while ready:
        url = min(ready, key=ready.get)  # the first of those given, where they are equal
        pause = max(0.0, ready[url] - time.monotonic())
        if waited + pause > LONGEST_IN_ALL:
            print(f'fetch-pinned: gave up: waiting {pause:.0f}s more for {url} would be longer than '
                  f'{LONGEST_IN_ALL}s in all', file=sys.stderr)
            return code
        time.sleep(pause)
        waited += pause
        asked[url] += 1
        try:
            return download(url, sha256)
        except (OSError, http.client.HTTPException, WrongChecksum) as error:
            tries = tries_for(error)
            print(f'fetch-pinned: try {asked[url]} of {tries} for {url} failed: {error}', file=sys.stderr)
            if can_pass(error):
                code = 3
            if asked[url] >= tries:
                if tries > 1:
                    print(f'fetch-pinned: gave up after {asked[url]} tries: {url}', file=sys.stderr)
                del ready[url]
                continue
            wait = max(min(first_wait * 2 ** (asked[url] - 1), LONGEST_WAIT), retry_after(error))
            ready[url] = time.monotonic() + wait
    return code


def main(url, sha256, destination, *others):
    destination = pathlib.Path(destination)
    if destination.exists() and hashlib.sha256(destination.read_bytes()).hexdigest() == sha256:
        return 0
    content = fetch([url, *others], sha256)
    if isinstance(content, int):
        return content
    destination.parent.mkdir(parents=True, exist_ok=True)
    partial = destination.with_name(f'{destination.name}.{os.getpid()}')
    partial.write_bytes(content)
    partial.replace(destination)
    return 0


if __name__ == '__main__':
    if len(sys.argv) < 4:
        sys.exit('usage: fetch-pinned.py <url> <sha256> <destination> [<another url>...]')
    sys.exit(main(*sys.argv[1:]))
