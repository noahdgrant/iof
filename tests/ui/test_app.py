"""The web application under /ui/next (design/ui.md): sign-in, the shell, the themes and the
flag list. Every page it reaches is checked for accessibility in both themes (IOF-322), and,
as in every test here, fails on a request to another host."""
import datetime
import os
import pathlib
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from conftest import ADMIN, VIEWER
from server import Server

# The rules of WCAG 2.2 level A and AA.
WCAG = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]


@pytest.fixture(scope="session")
def axe():
    """The source of axe-core, which the web application's packages hold."""
    program = os.environ.get("IOF_AXE")
    if not program:
        raise RuntimeError("IOF_AXE names no axe-core; run the tests with scripts/check.sh ui")
    return pathlib.Path(program).read_text()


class App:
    """What a person does in the web application."""

    def __init__(self, page, server, shot, watch, axe):
        self.page, self.server, self.shot, self.watch, self.axe = page, server, shot, watch, axe
        # A page with nobody signed in asks who is, and is answered 401.
        watch.expect_refusal(f"{server.url}/ui/api/session", 401)

    def open(self, path="flags"):
        self.page.goto(f"{self.server.url}/ui/next/{path}")

    def sign_in(self, person=ADMIN, path="flags"):
        self.server.provider.person = person
        self.open(path)
        self.page.get_by_role("link", name="Sign in").click()
        self.loaded()

    def loaded(self):
        """The flag list has its answer. Leaving before it would drop the request, which
        counts as trouble."""
        self.heading("Flags")
        status = self.page.get_by_role("status")
        expect(status.or_(self.page.get_by_role("alert"))).to_be_visible()

    def heading(self, name):
        """The page's heading, which its title says too (WCAG 2.4.2)."""
        expect(self.page.get_by_role("heading", level=1, name=name, exact=True)).to_be_visible()
        expect(self.page).to_have_title(f"{name} · IoF")

    def check(self, state, without=()):
        """A screenshot of the page in each theme, no accessibility violation in either, of
        any rule but those `without` names, and no sideways scrolling in a window 320 pixels
        wide (WCAG 1.4.10)."""
        self.shot(state)
        for scheme in ("light", "dark"):
            self.page.emulate_media(color_scheme=scheme)
            dark = re.compile(r"\bdark\b")
            html = expect(self.page.locator("html"))
            (html.to_have_class if scheme == "dark" else html.not_to_have_class)(dark)
            self.page.evaluate(self.axe)
            violations = self.page.evaluate(
                """([tags, without]) => axe.run(document, {
                    runOnly: tags, preload: false,
                    rules: Object.fromEntries(without.map(rule => [rule, {enabled: false}])),
                }).then(result =>
                    result.violations.map(v => `${v.id}: ${v.nodes.map(n => n.target).join(", ")}`))""",
                [WCAG, list(without)],
            )
            assert violations == [], f"{state} in {scheme}"
        self.page.emulate_media(color_scheme=None)
        wide = self.page.viewport_size
        self.page.set_viewport_size({"width": 320, "height": wide["height"]})
        width = self.page.evaluate("document.documentElement.scrollWidth")
        assert width <= 320, f"{state} scrolls sideways in a narrow window"
        self.page.set_viewport_size(wide)

    def names(self):
        """The flag names the list shows, in its order."""
        return self.page.locator("tbody tr td:nth-child(2) > div > span:first-child")

    def row(self, name):
        return self.page.locator("tbody tr").filter(has=self.page.get_by_text(name, exact=True))

    def account(self):
        """Who is signed in, their theme and their way out, at the foot of the rail."""
        return self.page.get_by_role("group", name="Account")

    def flag_count(self):
        return self.page.get_by_role("status")


@pytest.fixture
def app(page, server, shot, watch, axe):
    return App(page, server, shot, watch, axe)


def test_sign_in_returns_to_the_page_and_sign_out_leaves_it(app, seeded):
    app.server.provider.person = ADMIN
    app.open("flags?q=boot")
    app.heading("Sign in")
    app.check("sign-in")

    app.page.get_by_role("link", name="Sign in").click()

    app.heading("Flags")
    assert app.page.url == f"{app.server.url}/ui/next/flags?q=boot"
    expect(app.page.get_by_label("Search")).to_have_value("boot")
    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.account()).to_contain_text("Ada Admin (admin)")

    app.page.get_by_role("button", name="Sign out").click()

    # The page has its answer once it offers the link.
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()
    app.open()
    app.heading("Sign in")
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()


def test_a_session_that_ends_sends_the_person_to_sign_in_and_back(app, seeded):
    app.sign_in()
    app.page.context.clear_cookies()
    app.watch.expect_refusal(f"{app.server.url}/ui/api/v1/flags?limit=50&q=boot", 401)

    app.page.get_by_label("Search").fill("boot")

    app.heading("Sign in")
    app.page.get_by_role("link", name="Sign in").click()
    expect(app.names()).to_have_text(["fast-boot"])


def test_sign_in_off(tmp_path, page, shot, watch, axe, context):
    (tmp_path / "off").mkdir()
    server = Server(tmp_path / "off", sign_in=False)
    try:
        watch.__init__(context, hosts=[server.url])
        app = App(page, server, shot, watch, axe)
        app.open("sign-in")
        expect(page.get_by_role("main")).to_contain_text("Sign-in to the web UI is off on this server")
        expect(page.get_by_role("link", name="Sign in")).to_have_count(0)
        app.check("sign-in-off")
    finally:
        server.close()


def test_the_flag_list_shows_each_flags_state_kill_settings_and_owners(app, seeded):
    app.server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "25%"})
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    app.server.api("PUT", "/v1/flags/fast-boot/state", {"state": "deprecated"})
    # A description is text, however it reads.
    hostile = '<img src="https://elsewhere.example/x">'
    app.server.api("POST", "/v1/flags", {"name": "odd", "description": hostile})

    app.sign_in()

    expect(app.names()).to_have_text(["fast-boot", "new-ui", "odd"])
    expect(app.row("new-ui")).to_contain_text("The new display")
    expect(app.row("new-ui")).to_contain_text(re.compile(r"All devices: 25% \(\d of 2 in\), Group lab"))
    expect(app.row("new-ui")).to_contain_text("active")
    marker = app.page.locator("tbody tr td:first-child")
    expect(marker).to_have_text(["Off", "On", "Off"])
    expect(app.row("fast-boot")).to_contain_text("No devices")
    expect(app.row("fast-boot")).to_contain_text("deprecated")
    expect(app.row("fast-boot")).to_contain_text(re.compile("killed.*by seed at .* UTC", re.S))
    expect(app.row("odd")).to_contain_text(hostile)
    expect(app.page.get_by_role("status")).to_have_text("3 flags")
    app.check("flags")


def test_each_flag_is_one_line_at_1280_pixels(app, server):
    long = "A description that goes on well past the room its cell has " * 4
    name = "a-flag-with-a-name-" + "that-is-long-" * 3 + "indeed"
    server.api("POST", "/v1/flags", {"name": name, "description": long})
    for group in ["greenhouses-in-the-north", "greenhouses-in-the-south", "bench-devices"]:
        server.api("POST", "/v1/groups", {"name": group})
        server.api("PUT", f"/v1/flags/{name}/settings/groups/{group}", {"value": "on"})
    server.api("PUT", f"/v1/flags/{name}/settings/all", {"value": "25%"})
    server.api("PUT", f"/v1/flags/{name}/state", {"state": "made_default"})
    server.api("POST", "/v1/flags", {"name": "killed-one", "description": long})
    server.api("PUT", "/v1/flags/killed-one/kill")
    server.api("POST", "/v1/flags", {"name": "plain"})
    app.page.set_viewport_size({"width": 1280, "height": 720})

    app.sign_in()

    expect(app.names()).to_have_count(3)
    # A row of one line is the height of any other, and no taller than a line and its padding.
    heights = app.page.locator("tbody tr").evaluate_all(
        "rows => rows.map(row => Math.round(row.getBoundingClientRect().height))"
    )
    assert max(heights) - min(heights) <= 1 and max(heights) <= 44, heights
    description = app.row(name).get_by_text(long.strip())
    assert description.evaluate("e => e.scrollWidth > e.clientWidth"), "the description is not cut to fit"
    table = app.page.get_by_role("region", name="Table")
    assert table.evaluate("e => e.scrollWidth <= e.clientWidth"), "the table scrolls sideways"
    app.check("one-line")


def test_the_rail_groups_the_pages_and_the_list_has_no_control_that_changes_a_flag(app, seeded):
    app.sign_in()

    pages = app.page.get_by_role("navigation", name="Pages")
    expect(pages.get_by_role("heading")).to_have_text(["Release"])
    expect(pages.get_by_role("link")).to_have_text(["Flags"])
    expect(pages.get_by_role("link", name="Flags")).to_have_attribute("aria-current", "page")
    expect(app.page.get_by_role("navigation", name="Project")).to_contain_text("default")

    main = app.page.get_by_role("main")
    for role in ["switch", "checkbox"]:
        expect(main.get_by_role(role)).to_have_count(0)
    # The buttons of the page sort, filter by an owner and turn its pages.
    expect(main.get_by_role("button")).to_have_text(
        ["Flag ↑", "State", "key seed", "key seed", "Previous", "Next"]
    )
    expect(main.get_by_role("button", name="Previous")).to_be_disabled()
    expect(main.get_by_role("button", name="Next")).to_be_disabled()


def test_the_flag_list_is_searched_filtered_and_sorted(app, seeded):
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    app.server.api("POST", "/v1/flags", {"name": "zeta", "description": "Last"})
    app.sign_in()
    page = app.page

    page.get_by_label("Search").fill("display")
    expect(app.names()).to_have_text(["new-ui"])
    assert page.url.endswith("/ui/next/flags?q=display")

    page.get_by_label("Search").fill("")
    expect(app.names()).to_have_text(["fast-boot", "new-ui", "zeta"])

    page.get_by_label("Killed").select_option("true")
    expect(app.names()).to_have_text(["fast-boot"])
    page.get_by_label("Killed").select_option("false")
    expect(app.names()).to_have_text(["new-ui", "zeta"])
    page.get_by_label("Killed").select_option("")

    page.get_by_label("State").select_option("retired")
    expect(page.get_by_role("main")).to_contain_text("No flags match.")
    app.check("no-match")
    page.get_by_label("State").select_option("")

    page.get_by_role("button", name="Flag", exact=True).click()
    expect(app.names()).to_have_text(["zeta", "new-ui", "fast-boot"])
    expect(page.get_by_role("columnheader", name="Flag")).to_have_attribute("aria-sort", "descending")

    app.row("zeta").get_by_role("button", name=re.compile("seed")).click()
    expect(page.get_by_role("button", name=re.compile(r"^Owner: .*remove"))).to_be_visible()
    expect(app.names()).to_have_text(["zeta", "new-ui", "fast-boot"])
    page.get_by_role("button", name=re.compile("^Owner:")).click()
    expect(page.get_by_role("button", name=re.compile("^Owner:"))).to_have_count(0)


def test_a_search_still_waiting_keeps_the_filter_picked_after_it(app, seeded):
    app.server.api("POST", "/v1/flags", {"name": "boot-log"})
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    clock = app.page.clock
    clock.install(time=datetime.datetime(2030, 1, 1))
    app.sign_in()
    # The clock stands still, so the search still waits when the filter is picked.
    clock.pause_at(datetime.datetime(2030, 1, 2))
    app.page.get_by_label("Search").fill("boot")
    app.page.get_by_label("Killed").select_option("true")

    clock.run_for(1000)
    clock.resume()

    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.page).to_have_url(re.compile(r"[?&]q=boot\b"))
    expect(app.page).to_have_url(re.compile(r"[?&]killed=true\b"))


def test_the_search_box_follows_the_url_when_the_person_goes_back(app, seeded):
    app.sign_in()
    search = app.page.get_by_label("Search")
    search.fill("boot")
    expect(app.names()).to_have_text(["fast-boot"])
    app.page.get_by_role("button", name="Flag", exact=True).click()
    expect(app.page).to_have_url(re.compile("sort=-name"))
    search.fill("display")
    expect(app.names()).to_have_text(["new-ui"])

    app.page.go_back()

    expect(search).to_have_value("boot")
    expect(app.names()).to_have_text(["fast-boot"])


def test_a_new_search_or_filter_starts_at_the_first_page(app, server):
    for number in range(60):
        server.api("POST", "/v1/flags", {"name": f"flag-{number:02}"})
    app.sign_in()
    page = app.page

    page.get_by_role("button", name="Next").click()
    expect(app.names()).to_have_count(10)
    page.get_by_label("Killed").select_option("false")
    expect(app.names()).to_have_count(50)
    assert "cursor" not in page.url

    page.get_by_role("button", name="Next").click()
    expect(app.names()).to_have_count(10)
    page.get_by_label("Search").fill("flag")
    expect(app.names()).to_have_count(50)
    assert "cursor" not in page.url

    page.get_by_role("button", name="Next").click()
    expect(app.names()).to_have_count(10)
    page.get_by_role("button", name="Flag", exact=True).click()
    expect(app.names().first).to_have_text("flag-59")
    assert "cursor" not in page.url


def test_a_link_to_a_later_page_leads_back_to_the_first(app, server):
    for number in range(60):
        server.api("POST", "/v1/flags", {"name": f"flag-{number:02}"})
    cursor = server.api("GET", "/v1/flags?limit=50")["next_cursor"]
    app.sign_in()
    app.open(f"flags?{urllib.parse.urlencode({'cursor': cursor})}")
    expect(app.names()).to_have_count(10)

    app.page.get_by_role("button", name="First").click()

    expect(app.names()).to_have_count(50)
    expect(app.names().first).to_have_text("flag-00")


def test_a_person_who_is_signed_in_goes_from_the_sign_in_page_to_the_flags(app, server):
    app.sign_in()

    app.open("sign-in")

    app.loaded()
    assert app.page.url == f"{server.url}/ui/next/flags"


def test_a_limited_person_with_a_role_only_in_another_project_goes_to_it(app, server):
    server.api("POST", "/v1/projects", {"name": "meters"})
    server.api("POST", "/v1/groups", {"name": "lab"}, project="meters")
    # Nia signs in with no role anywhere, and an admin of another project then gives one.
    app.watch.expect_refusal(f"{server.url}/ui/api/v1/flags?limit=50")
    app.sign_in({"subject": "nia", "name": "Nia Nobody", "groups": []})
    nia = server.api("GET", "/v1/people")["people"][0]["id"]
    access = {"role": "viewer", "groups": ["lab"], "own_flags": True}
    server.api("PUT", f"/v1/people/{nia}/access", access, project="meters")

    app.open()

    app.loaded()
    assert app.page.url == f"{server.url}/ui/next/flags?project=meters"
    expect(app.account()).to_contain_text("Nia Nobody (viewer, limited to lab, own flags only)")
    app.check("limited")


def test_a_session_that_cannot_be_read_says_the_page_is_not_loaded(app, server):
    app.sign_in()
    session = f"{server.url}/ui/api/session"
    app.watch.expect_refusal(session, 500)
    app.page.route(session, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))

    app.page.reload()

    app.heading("Not loaded")
    expect(app.page.get_by_role("alert")).to_have_text("the database is gone")
    app.check("not-loaded")


def test_only_the_page_shown_is_loaded(app, server):
    for number in range(60):
        server.api("POST", "/v1/flags", {"name": f"flag-{number:02}"})
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    app.sign_in()

    expect(app.names()).to_have_count(50)
    expect(app.page.get_by_role("status")).to_have_text("60 flags")
    app.page.get_by_role("button", name="Next").click()
    expect(app.names()).to_have_text([f"flag-{number}" for number in range(50, 60)])
    app.check("second-page")
    app.page.get_by_role("button", name="Previous").click()
    expect(app.names()).to_have_count(50)

    lists = [urllib.parse.urlsplit(url) for url in asked if "/ui/api/v1/" in url]
    assert lists, "the page asked for no list"
    for url in lists:
        assert urllib.parse.parse_qs(url.query)["limit"] == ["50"], url.geturl()


def test_no_flags_and_a_viewer(app, server):
    app.sign_in(VIEWER)

    expect(app.page.get_by_role("main")).to_contain_text("No flags yet.")
    expect(app.account()).to_contain_text("Vic Viewer (viewer)")
    app.check("no-flags")


def test_a_person_with_no_role_is_told_what_they_need(app, server):
    app.watch.expect_refusal(f"{server.url}/ui/api/v1/flags?limit=50")

    app.sign_in({"subject": "nia", "name": "Nia Nobody", "groups": []})

    expect(app.page.get_by_role("alert")).to_contain_text("role")
    expect(app.account()).to_contain_text("Nia Nobody (no role)")
    app.check("no-role")


def test_the_theme_follows_the_browser_until_the_person_chooses(app, server):
    page = app.page
    page.emulate_media(color_scheme="dark")
    app.sign_in()
    html = page.locator("html")
    dark = re.compile(r"\bdark\b")
    expect(html).to_have_class(dark)
    page.emulate_media(color_scheme="light")
    expect(html).not_to_have_class(dark)

    page.get_by_role("button", name="Theme: Auto").click()
    expect(page.get_by_role("menuitemradio", name="Auto")).to_be_checked()
    page.get_by_role("menuitemradio", name="Dark").click()

    expect(html).to_have_class(dark)
    page.reload()
    app.loaded()
    expect(html).to_have_class(dark)
    expect(page.get_by_role("button", name="Theme: Dark")).to_be_visible()


def test_the_theme_menu_is_accessible(app, server):
    app.sign_in()
    page = app.page
    page.get_by_role("button", name="Theme: Auto").click()
    menu = page.get_by_role("menu")
    expect(menu).to_be_visible()
    # An open menu hides the rest of the page from screen readers and holds the focus, so
    # the links it hides can't be reached: the rule that says otherwise is left out here.
    page.keyboard.press("Tab")
    expect(page.locator("[role=menu]:focus, [role=menu] :focus")).to_have_count(1)
    app.check("theme-menu", without=["aria-hidden-focus"])


def test_each_project_shows_its_own_flags(app, seeded):
    app.server.api("POST", "/v1/projects", {"name": "meters"})
    app.server.api("POST", "/v1/flags", {"name": "meter-only"}, project="meters")
    app.sign_in()
    ada = app.server.api("GET", "/v1/people")["people"][0]["id"]
    app.server.api("PUT", f"/v1/people/{ada}/install-admin", {"install_admin": True})
    app.page.reload()
    projects = app.page.get_by_role("navigation", name="Project")

    projects.get_by_role("button", name="Project default").click()
    app.page.get_by_role("menuitem", name="meters").click()

    expect(app.names()).to_have_text(["meter-only"])
    assert app.page.url.endswith("/ui/next/flags?project=meters")
    app.check("other-project")
    projects.get_by_role("button", name="Project meters").click()
    app.page.get_by_role("menuitem", name="default").click()
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])


def test_the_licence_notices_are_offered(app, server):
    app.sign_in()

    link = app.page.get_by_role("link", name="Licences").get_attribute("href")
    notices = app.page.request.get(urllib.parse.urljoin(server.url, link))

    assert "react 19" in notices.text()


def test_a_path_that_is_no_page_says_so(app, server):
    app.sign_in()

    app.open("nothing-here")

    app.heading("No such page")
    app.check("no-such-page")
