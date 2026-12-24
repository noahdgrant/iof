"""The watch every browser test runs under (watch.py): each kind of trouble a page can
have is noted, and a page with none leaves it empty."""
import pytest

from watch import Watch, until

ORIGIN = "http://ui.test"


def serve(page, body, status=200):
    """Answers the page at ORIGIN with `body`, and its /gone with a 404."""

    def answer(route):
        if route.request.url.endswith("/gone"):
            route.fulfill(status=404, body="")
        elif route.request.url.endswith("/dropped"):
            route.abort("connectionreset")
        else:
            route.fulfill(status=status, content_type="text/html", body=body)

    page.route(f"{ORIGIN}/**", answer)


@pytest.mark.parametrize(
    "body, noted",
    [
        ("<p>fine</p>", []),
        ('<script>console.error("boom")</script>', ["console error: boom"]),
        ('<script>throw new Error("thrown")</script>', ["page error: thrown"]),
        (
            f'<img src="{ORIGIN}/gone">',
            [
                f"404 from GET {ORIGIN}/gone",
                "console error: Failed to load resource: the server responded with a "
                "status of 404 (Not Found)",
            ],
        ),
        (
            f'<img src="{ORIGIN}/dropped">',
            [
                f"failed request: GET {ORIGIN}/dropped: net::ERR_CONNECTION_RESET",
                "console error: Failed to load resource: net::ERR_CONNECTION_RESET",
            ],
        ),
    ],
    ids=["nothing", "console-error", "page-error", "error-status", "failed-request"],
)
def test_notes_what_goes_wrong(context, body, noted):
    watch = Watch(context)
    page = context.new_page()
    serve(page, body)
    page.goto(ORIGIN, wait_until="networkidle")
    assert sorted(watch.problems) == sorted(noted)


def test_notes_a_request_to_another_host(context):
    watch = Watch(context, hosts=[ORIGIN])
    page = context.new_page()
    serve(page, '<img src="http://other.test/logo.png">')
    page.route("http://other.test/**", lambda route: route.fulfill(status=200, body=""))
    page.goto(ORIGIN, wait_until="networkidle")
    assert watch.problems == ["request to another host: http://other.test/logo.png"]


FONT = f"{ORIGIN}/text.woff2"
WITH_FONT = f'<style>@font-face {{ font-family: F; src: url("{FONT}") }} p {{ font-family: F }}</style><p>text</p>'


WITHOUT_FONT = "<p>text</p>"


@pytest.mark.parametrize(
    "then, noted",
    [
        ([("/sign-in", WITH_FONT)], []),
        # The sign-in page need not show text in every font the page before it did.
        ([("/sign-in", WITHOUT_FONT), ("/flags", WITH_FONT)], []),
        ([("/sign-in", WITHOUT_FONT), ("/flags", WITHOUT_FONT)], [f"failed request: GET {FONT}: net::ERR_ABORTED"]),
        ([("/flags", WITH_FONT)], [f"failed request: GET {FONT}: net::ERR_ABORTED"]),
        ([("/flags", WITHOUT_FONT), ("/sign-in", WITH_FONT)], [f"failed request: GET {FONT}: net::ERR_ABORTED"]),
    ],
    ids=["loaded-by-sign-in", "loaded-after-sign-in", "never-loaded", "left-for-another-page", "then-loaded-by-sign-in"],
)
def test_a_font_dropped_for_the_sign_in_page_is_trouble_unless_it_loads_later(context, then, noted):
    watch = Watch(context)
    page = context.new_page()
    asked = []

    def font(route):
        # The first page's never comes, so leaving that page drops it.
        asked.append(route)
        if len(asked) > 1:
            route.fulfill(status=200, content_type="font/woff2", body="")

    serve(page, WITH_FONT)
    bodies = {ORIGIN + path: body for path, body in then}
    for url in bodies:
        page.route(url, lambda route: route.fulfill(content_type="text/html", body=bodies[route.request.url]))
    page.route(FONT, font)
    page.goto(ORIGIN, wait_until="commit")
    until(page, lambda: asked, "the page asks for the font")

    for url in bodies:
        page.goto(url, wait_until="networkidle")

    assert watch.problems == noted


def test_only_a_count_the_flag_list_gave_up_is_no_trouble(context):
    watch = Watch(context)
    page = context.new_page()
    serve(page, "<p>fine</p>")
    page.goto(ORIGIN)
    asked, dropped = [], []
    page.route("**/flags**", lambda route: asked.append(route))
    page.on("requestfailed", lambda request: dropped.append(request))

    for url in ["/flags?limit=50&counts=true", "/flags/v1/import/preview/counts", "/flags?limit=50"]:
        page.evaluate(
            """url => {
                window.gone = new AbortController();
                fetch(url, { signal: gone.signal }).catch(() => {});
            }""",
            url,
        )
        until(page, lambda: len(asked) > len(dropped), f"a request for {url}")
        page.evaluate("gone.abort()")
        until(page, lambda: len(asked) == len(dropped), f"{url} given up")

    assert watch.problems == [f"failed request: GET {ORIGIN}/flags?limit=50: net::ERR_ABORTED"]
