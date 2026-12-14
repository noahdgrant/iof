"""What goes wrong in a browser while a test drives it. A page can look right and still
have failed to load its stylesheet or broken its own security policy, so every browser test
fails on any of these, and on a request to a host that is not the test's own."""
import urllib.parse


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
        # Playwright marks each handler it is given, which a set's own methods refuse.
        context.on("request", lambda request: self._out.add(request))
        context.on("requestfinished", lambda request: self._out.discard(request))
        context.on("requestfailed", lambda request: self._out.discard(request))
        context.on("console", self._console)
        context.on("weberror", lambda error: self.problems.append(f"page error: {error.error.message}"))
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
        which counts as trouble."""
        quiet = 0
        for _ in range(500):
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
        if request.url not in self._lost:
            self.problems.append(self._failure(request, request.failure))

    def _finished(self, request):
        """The web application sends a person who is not signed in on to sign in as soon as
        the server says so, which can drop a font the page they asked for had begun to load.
        That is not trouble once the sign-in page has loaded the same font. A font that never
        loads still is, and so is one dropped by leaving any other way."""
        if request.resource_type == "font" and urllib.parse.urlsplit(request.frame.url).path == "/sign-in":
            dropped = self._failure(request, "net::ERR_ABORTED")
            self.problems = [problem for problem in self.problems if problem != dropped]

    @staticmethod
    def _failure(request, why):
        return f"failed request: {request.method} {request.url}: {why}"

    def _response(self, response):
        if response.status >= 400 and self._refused.get(response.url) != response.status:
            self.problems.append(f"{response.status} from {response.request.method} {response.url}")
