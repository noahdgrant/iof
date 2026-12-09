"""What goes wrong in a browser while a test drives it. A page can look right and still
have failed to load its stylesheet or broken its own security policy, so every browser test
fails on any of these."""


class Watch:
    """Notes each console error, uncaught error, failed request and error status of the
    pages of a browser context, those opened after this is made."""

    def __init__(self, context):
        self.problems = []
        self._refused = {}
        context.on("console", self._console)
        context.on("weberror", lambda error: self.problems.append(f"page error: {error.error.message}"))
        context.on("requestfailed", self._failed)
        context.on("response", self._response)

    def expect_refusal(self, url, status=403):
        """A test that asks for a refused change names the URL that answers it, with 403
        unless it says another status, so that answer, and the console's line about it, are
        not trouble."""
        self._refused[url] = status

    def _console(self, message):
        status = self._refused.get(message.location["url"])
        refusal = status is not None and f"status of {status}" in message.text
        if message.type == "error" and not refusal:
            self.problems.append(f"console error: {message.text}")

    def _failed(self, request):
        self.problems.append(f"failed request: {request.method} {request.url}: {request.failure}")

    def _response(self, response):
        if response.status >= 400 and self._refused.get(response.url) != response.status:
            self.problems.append(f"{response.status} from {response.request.method} {response.url}")
