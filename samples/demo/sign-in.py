#!/usr/bin/env python3
"""Signs in to IoF's web UI through the demo image's Dex as a browser does, and prints
what /api/session says of the person: the image's start script signs each person in once so
that IoF knows them, and scripts/test-demo.sh checks each can sign in.

usage: sign-in.py <IoF URL> <email> <password>
"""

import http.cookiejar
import sys
import urllib.parse
import urllib.request
from html.parser import HTMLParser


class Localhost(http.cookiejar.DefaultCookiePolicy):
    """IoF's session cookie is Secure, which a browser sends to http://localhost too."""

    def return_ok_secure(self, cookie, request):
        host = urllib.parse.urlsplit(request.get_full_url()).hostname
        return host in ("localhost", "127.0.0.1") or super().return_ok_secure(cookie, request)


class Form(HTMLParser):
    """The action of Dex's login form."""

    action = None

    def handle_starttag(self, tag, attrs):
        if tag == "form" and self.action is None:
            self.action = dict(attrs).get("action", "")


def sign_in(base, email, password):
    """The browser that is signed in, and the text of its session."""
    opener = urllib.request.build_opener(
        urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar(Localhost()))
    )
    # IoF sends the browser to Dex, which shows its login form.
    with opener.open(f"{base}/sign-in/start") as page:
        form = Form()
        form.feed(page.read().decode())
        login = urllib.parse.urljoin(page.url, form.action or page.url)
    if form.action is None:
        sys.exit(f"sign-in.py: Dex showed no login form at {page.url}")
    body = urllib.parse.urlencode({"login": email, "password": password}).encode()
    # Dex sends the browser back to IoF's /callback, which signs the person in.
    with opener.open(login, data=body) as page:
        page.read()
    with opener.open(f"{base}/api/session") as session:
        return opener, session.read().decode()


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    try:
        print(sign_in(*sys.argv[1:])[1])
    except urllib.error.HTTPError as error:
        sys.exit(f"sign-in.py: {error.url} answered {error.code}: {error.read().decode()}")
