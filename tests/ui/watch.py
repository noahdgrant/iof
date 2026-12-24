"""What goes wrong in a browser while a test drives it. A page can look right and still
have failed to load its stylesheet or broken its own security policy, so every browser test
fails on any of these, and on a request to a host that is not the test's own."""
import time
import urllib.parse


def until(page, happened, what):
    """Waits until `happened()`, of something the test notes as the browser tells of it, such
    as a request it holds back. `what` is said when it never does."""
    hung = time.monotonic() + 60
    while not happened():
        assert time.monotonic() < hung, f"never: {what}"
        # pause: Playwright runs the test's handlers only while it is waited on, and has no
        # wait for what they note.
        page.wait_for_timeout(10)


def at_rest(page):
    """Waits until the page has drawn, and has done all the work it had: what it does of an
    event or an answer it has is done by then, so a test can say that something did not
    happen."""
    page.evaluate("new Promise(done => requestAnimationFrame(() => requestIdleCallback(() => done())))")


class Watch:
    """Notes each console error, uncaught error, failed request and error status of the
    pages of a browser context, those opened after this is made. With `hosts`, the URLs
    of the test's own servers, it also notes a request that goes anywhere else."""

    def __init__(self, context, hosts=()):
        self.problems = []
        self._hosts = {urllib.parse.urlsplit(url).netloc for url in hosts}
        if hosts:
            context.on("request", self._request)
        self._lost = set()
        self._refused = {}
        self._out = set()
        # The page last asked for, and each font that leaving for sign-in dropped, with the
        # trouble noted of it.
        self._document = ""
        self._dropped = []
        # Playwright marks each handler it is given, which a set's own methods refuse.
        context.on("request", lambda request: self._out.add(request))
        context.on("requestfinished", lambda request: self._out.discard(request))
        context.on("requestfailed", lambda request: self._out.discard(request))
        context.on("console", self._console)
        context.on("weberror", lambda error: self.problems.append(f"page error: {error.error.message}"))
        context.on("request", self._asked)
        context.on("requestfailed", self._failed)
        context.on("requestfinished", self._finished)
        context.on("response", self._response)

    def expect_refusal(self, url, status=403):
        """A test that asks for a refused change names the URL that answers it, with 403
        unless it says another status, so that answer, and the console's line about it, are
        not trouble."""
        self._refused[url] = status

    def expect_lost(self, url):
        """A test that drops the answer to a request names its URL, so that neither the
        request nor the console's line about it is trouble."""
        self._lost.add(url)

    def settle(self, page):
        """Waits until no request has been out for a moment: the web application asks for
        more once it has its first answers, and leaving a page drops those still out,
        which counts as trouble. The moment is longer than the 250 ms the application waits
        for a person to stop typing before it asks."""
        quiet = 0
        for _ in range(500):
            # pause: only time tells that no request follows.
            page.wait_for_timeout(20)
            quiet = 0 if self._out else quiet + 1
            if quiet == 15:
                return
        raise AssertionError(f"requests still out: {[request.url for request in self._out]}")

    def _console(self, message):
        if message.location["url"] in self._lost:
            return
        status = self._refused.get(message.location["url"])
        refusal = status is not None and f"status of {status}" in message.text
        if message.type == "error" and not refusal:
            self.problems.append(f"console error: {message.text}")

    def _request(self, request):
        # A data: or blob: URL names no host.
        url = urllib.parse.urlsplit(request.url)
        if url.netloc and url.netloc not in self._hosts:
            self.problems.append(f"request to another host: {request.url}")

    def _failed(self, request):
        """The web application sends a person who is not signed in on to sign in as soon as
        the server says so, which can drop a font the page they asked for had begun to load.
        That is not trouble once the font has loaded after all, by the sign-in page or, as
        that need not use it, a later one. A font that never loads still is, and so is one
        dropped by leaving for any other page."""
        if request.url in self._lost or self._is_given_up(request):
            return
        problem = f"failed request: {request.method} {request.url}: {request.failure}"
        self.problems.append(problem)
        if request.resource_type == "font" and request.failure == "net::ERR_ABORTED":
            if self._path(self._document) == "/sign-in" != self._path(request.frame.url):
                self._dropped.append((request.url, problem))

    @staticmethod
    def _is_given_up(request):
        """Whether the flag list or the import dialog gave up a count of devices it no longer
        needs, which is how it has the server stop counting."""
        url = urllib.parse.urlsplit(request.url)
        counting = "counts=true" in url.query.split("&") or url.path.endswith("/v1/import/preview/counts")
        return counting and request.failure == "net::ERR_ABORTED"

    def _finished(self, request):
        for dropped in [each for each in self._dropped if each[0] == request.url]:
            self._dropped.remove(dropped)
            self.problems.remove(dropped[1])

    def _asked(self, request):
        if request.resource_type == "document":
            self._document = request.url

    @staticmethod
    def _path(url):
        return urllib.parse.urlsplit(url).path

    def _response(self, response):
        if response.status >= 400 and self._refused.get(response.url) != response.status:
            self.problems.append(f"{response.status} from {response.request.method} {response.url}")
