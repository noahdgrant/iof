"""The web application served from / (design/ui.md): sign-in, the shell, the themes, the
flag list and a flag's page. Every page it reaches is checked for accessibility in both themes (IOF-322), and,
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
        watch.expect_refusal(f"{server.url}/api/session", 401)

    def open(self, path="flags"):
        self.settle()
        self.page.goto(f"{self.server.url}/{path}")

    def sign_in(self, person=ADMIN, path="flags"):
        self.server.provider.person = person
        self.open(path)
        self.follow_sign_in()
        self.loaded()

    def follow_sign_in(self):
        """Leaves the sign-in page by its link, once its fonts are there: the link shows
        before they are, and leaving then drops them, which counts as trouble."""
        link = self.page.get_by_role("link", name="Sign in")
        expect(link).to_be_visible()
        self.settle()
        link.click()

    def loaded(self):
        """The flag list has its answer. Leaving before it would drop the request, which
        counts as trouble."""
        self.heading("Flags")
        status = self.page.get_by_role("status")
        expect(status.or_(self.page.get_by_role("alert"))).to_be_visible()
        self.settle()

    def settle(self):
        self.watch.settle(self.page)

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
        return self.page.locator("tbody tr td:first-child a")

    def row(self, name):
        return self.page.locator("tbody tr").filter(has=self.page.get_by_text(name, exact=True))

    def account(self):
        """Who is signed in, and their settings and way out, at the foot of the rail."""
        return self.page.get_by_role("group", name="Account")

    def settings(self):
        """Opens the settings menu."""
        self.page.get_by_role("button", name="Settings").click()
        expect(self.page.get_by_role("menu")).to_be_visible()

    def switch(self, name):
        """The switch that turns the flag on or off in the list."""
        return self.page.get_by_role("switch", name=f"{name} on", exact=True)

    def choose_status(self, value):
        self.page.get_by_label("Status", exact=True).select_option(value)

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
    assert app.page.url == f"{app.server.url}/flags?q=boot"
    expect(app.page.get_by_label("Search")).to_have_value("boot")
    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.account()).to_contain_text("Ada Admin (admin)")

    app.settle()
    app.settings()
    app.page.get_by_role("menuitem", name="Sign out").click()

    # The page has its answer once it offers the link.
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()
    app.open()
    app.heading("Sign in")
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()


def test_a_session_that_ends_sends_the_person_to_sign_in_and_back(app, seeded):
    app.sign_in()
    app.page.context.clear_cookies()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags?limit=50&q=boot&state=active", 401)

    app.page.get_by_label("Search").fill("boot")

    app.heading("Sign in")
    app.follow_sign_in()
    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.page.get_by_label("Search")).to_have_value("boot")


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


def test_the_flag_list_shows_each_flags_switch_targeting_and_owners(app, seeded):
    app.server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "25%"})
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    # A description is text, however it reads.
    hostile = '<img src="https://elsewhere.example/x">'
    app.server.api("POST", "/v1/flags", {"name": "odd", "description": hostile})

    app.sign_in()

    expect(app.names()).to_have_text(["fast-boot", "new-ui", "odd"])
    expect(app.row("new-ui")).to_contain_text("The new display")
    expect(app.row("new-ui")).to_contain_text("25% of devices + lab")
    expect(app.row("new-ui")).to_contain_text("Rolling out")
    expect(app.switch("new-ui")).to_be_checked()
    expect(app.row("fast-boot")).to_contain_text("Disabled")
    expect(app.row("fast-boot")).to_contain_text("Off everywhere")
    expect(app.switch("fast-boot")).not_to_be_checked()
    expect(app.row("odd")).to_contain_text("No devices")
    expect(app.row("odd")).to_contain_text(hostile)
    expect(app.switch("odd")).not_to_be_checked()
    expect(app.flag_count()).to_have_text("3 of 3 active flags")
    app.check("flags")


def test_long_names_and_descriptions_are_cut_to_fit_at_1280_pixels(app, server):
    long = "A description that goes on well past the room its cell has " * 4
    name = "a-flag-with-a-name-" + "that-is-long-" * 3 + "indeed"
    server.api("POST", "/v1/flags", {"name": name, "description": long})
    for group in ["greenhouses-in-the-north", "greenhouses-in-the-south", "bench-devices"]:
        server.api("POST", "/v1/groups", {"name": group})
        server.api("PUT", f"/v1/flags/{name}/settings/groups/{group}", {"value": "on"})
    server.api("PUT", f"/v1/flags/{name}/settings/all", {"value": "25%"})
    server.api("POST", "/v1/flags", {"name": "killed-one", "description": long})
    server.api("PUT", "/v1/flags/killed-one/kill")
    server.api("POST", "/v1/flags", {"name": "plain"})
    app.page.set_viewport_size({"width": 1280, "height": 720})

    app.sign_in()

    expect(app.names()).to_have_count(3)
    # No cell runs to a third line.
    heights = app.page.locator("tbody tr").evaluate_all(
        "rows => rows.map(row => Math.round(row.getBoundingClientRect().height))"
    )
    assert max(heights) <= 64, heights
    for cut in [app.row(name).get_by_role("link"), app.row(name).get_by_text(long.strip())]:
        assert cut.evaluate("e => e.scrollWidth > e.clientWidth"), "the text is not cut to fit"
    table = app.page.get_by_role("region", name="Table")
    assert table.evaluate("e => e.scrollWidth <= e.clientWidth"), "the table scrolls sideways"
    app.check("cut-to-fit")


def test_the_rail_groups_the_pages_and_marks_those_not_built(app, seeded):
    app.sign_in()

    pages = app.page.get_by_role("navigation", name="Pages")
    expect(pages.get_by_role("heading")).to_have_text(["Release", "Fleet", "Govern"])
    expect(pages.get_by_role("link")).to_have_text(["Flags"])
    expect(pages.get_by_role("link", name="Flags")).to_have_attribute("aria-current", "page")
    expect(pages.get_by_text("Devices", exact=True)).to_have_attribute("aria-disabled", "true")
    expect(app.page.get_by_role("navigation", name="Project")).to_contain_text("default")


def test_a_change_from_the_list_is_confirmed_before_it_is_made(app, seeded):
    app.sign_in()
    dialog = app.page.get_by_role("dialog")

    app.switch("new-ui").click()
    expect(dialog).to_contain_text("Off on every device, whatever its settings say.")
    app.check("disable-confirm")
    dialog.get_by_role("button", name="Cancel").click()
    expect(dialog).to_have_count(0)
    expect(app.switch("new-ui")).to_be_checked()

    app.switch("new-ui").click()
    dialog.get_by_role("button", name="Disable").click()

    expect(app.switch("new-ui")).not_to_be_checked()
    expect(app.row("new-ui")).to_contain_text("Disabled")


def test_freezing_is_drawn_but_cannot_be_done_yet(app, seeded):
    app.sign_in()

    app.page.get_by_role("button", name="Freeze new-ui").click()

    dialog = app.page.get_by_role("dialog")
    expect(dialog).to_contain_text("The server can't freeze a flag yet")
    expect(dialog.get_by_role("button", name="Freeze")).to_be_disabled()
    app.check("freeze")


def test_a_flags_page_shows_its_rules(app, seeded):
    app.sign_in()

    app.page.get_by_role("link", name="new-ui", exact=True).click()

    app.heading("new-ui")
    expect(app.page.get_by_role("main")).to_contain_text("Targeting rules")
    expect(app.page.get_by_role("main")).to_contain_text("lab")
    app.settle()
    app.check("flag-page")


def test_the_flag_list_is_searched_filtered_and_sorted(app, seeded):
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    app.server.api("POST", "/v1/flags", {"name": "zeta", "description": "Last"})
    app.sign_in()
    page = app.page

    page.get_by_label("Search").fill("display")
    expect(app.names()).to_have_text(["new-ui"])
    assert page.url.endswith("/flags?q=display")

    page.get_by_label("Search").fill("")
    expect(app.names()).to_have_text(["fast-boot", "new-ui", "zeta"])

    app.choose_status("disabled")
    expect(app.names()).to_have_text(["fast-boot"])

    app.choose_status("dropped")
    expect(page.get_by_role("main")).to_contain_text("No flags match.")
    app.check("no-match")
    app.choose_status("active")

    page.get_by_role("button", name="Flag", exact=True).click()
    expect(app.names()).to_have_text(["zeta", "new-ui", "fast-boot"])
    expect(page.get_by_role("columnheader", name="Flag")).to_have_attribute("aria-sort", "descending")

    owner = page.get_by_label("Owner", exact=True)
    app.row("zeta").get_by_role("button", name="seed", exact=True).click()
    expect(owner).to_have_value(re.compile("^key:"))
    expect(app.names()).to_have_text(["zeta", "new-ui", "fast-boot"])
    owner.select_option("")
    expect(page).not_to_have_url(re.compile("owner="))


def test_a_search_still_waiting_keeps_the_filter_picked_after_it(app, seeded):
    app.server.api("POST", "/v1/flags", {"name": "boot-log"})
    app.server.api("PUT", "/v1/flags/fast-boot/kill")
    clock = app.page.clock
    clock.install(time=datetime.datetime(2030, 1, 1))
    app.sign_in()
    # The clock stands still, so the search still waits when the filter is picked.
    clock.pause_at(datetime.datetime(2030, 1, 2))
    app.page.get_by_label("Search").fill("boot")
    app.choose_status("disabled")

    clock.run_for(1000)
    clock.resume()

    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.page).to_have_url(re.compile(r"[?&]q=boot\b"))
    expect(app.page).to_have_url(re.compile(r"[?&]disabled=true\b"))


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
    app.choose_status("all")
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
    cursor = server.api("GET", "/v1/flags?limit=50&state=active")["next_cursor"]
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
    assert app.page.url == f"{server.url}/flags"


def test_a_limited_person_with_a_role_only_in_another_project_goes_to_it(app, server):
    server.api("POST", "/v1/projects", {"name": "meters"})
    server.api("POST", "/v1/groups", {"name": "lab"}, project="meters")
    # Nia signs in with no role anywhere, and an admin of another project then gives one.
    app.watch.expect_refusal(f"{server.url}/api/v1/flags?limit=50&state=active")
    app.watch.expect_refusal(f"{server.url}/api/v1/teams")
    app.sign_in({"subject": "nia", "name": "Nia Nobody", "groups": []})
    nia = server.api("GET", "/v1/people")["people"][0]["id"]
    access = {"role": "viewer", "groups": ["lab"], "own_flags": True}
    server.api("PUT", f"/v1/people/{nia}/access", access, project="meters")

    app.open()

    app.loaded()
    assert app.page.url == f"{server.url}/flags?project=meters"
    expect(app.account()).to_contain_text("Nia Nobody (viewer, limited to lab, own flags only)")
    app.check("limited")


def test_a_session_that_cannot_be_read_says_the_page_is_not_loaded(app, server):
    app.sign_in()
    session = f"{server.url}/api/session"
    app.watch.expect_refusal(session, 500)
    app.page.route(session, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))

    app.settle()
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
    expect(app.flag_count()).to_have_text("50 of 60 active flags")
    app.page.get_by_role("button", name="Next").click()
    expect(app.names()).to_have_text([f"flag-{number}" for number in range(50, 60)])
    app.check("second-page")
    app.page.get_by_role("button", name="Previous").click()
    expect(app.names()).to_have_count(50)

    lists = [url for url in map(urllib.parse.urlsplit, asked) if url.path == "/api/v1/flags"]
    assert lists, "the page asked for no list"
    for url in lists:
        assert urllib.parse.parse_qs(url.query)["limit"] == ["50"], url.geturl()


def test_no_flags_and_a_viewer(app, server):
    app.sign_in(VIEWER)

    expect(app.page.get_by_role("main")).to_contain_text("No active flags.")
    expect(app.account()).to_contain_text("Vic Viewer (viewer)")
    app.check("no-flags")


def test_a_person_with_no_role_is_told_what_they_need(app, server):
    app.watch.expect_refusal(f"{server.url}/api/v1/flags?limit=50&state=active")
    app.watch.expect_refusal(f"{server.url}/api/v1/teams")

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

    app.settings()
    expect(page.get_by_role("menuitemradio", name="Auto")).to_be_checked()
    page.get_by_role("menuitemradio", name="Dark").click()

    expect(html).to_have_class(dark)
    app.settle()
    page.reload()
    app.loaded()
    expect(html).to_have_class(dark)
    app.settings()
    expect(page.get_by_role("menuitemradio", name="Dark")).to_be_checked()


def test_the_settings_menu_is_accessible(app, server):
    app.sign_in()
    page = app.page
    app.settings()
    # An open menu hides the rest of the page from screen readers and holds the focus, so
    # the links it hides can't be reached: the rule that says otherwise is left out here.
    page.keyboard.press("Tab")
    expect(page.locator("[role=menu]:focus, [role=menu] :focus")).to_have_count(1)
    app.check("settings-menu", without=["aria-hidden-focus"])


def test_each_project_shows_its_own_flags(app, seeded):
    app.server.api("POST", "/v1/projects", {"name": "meters"})
    app.server.api("POST", "/v1/flags", {"name": "meter-only"}, project="meters")
    app.sign_in()
    ada = app.server.api("GET", "/v1/people")["people"][0]["id"]
    app.server.api("PUT", f"/v1/people/{ada}/install-admin", {"install_admin": True})
    app.settle()
    app.page.reload()
    projects = app.page.get_by_role("navigation", name="Project")

    projects.get_by_role("button", name="Project default").click()
    app.page.get_by_role("menuitem", name="meters").click()

    expect(app.names()).to_have_text(["meter-only"])
    assert app.page.url.endswith("/flags?project=meters")
    app.check("other-project")
    projects.get_by_role("button", name="Project meters").click()
    app.page.get_by_role("menuitem", name="default").click()
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])


def test_the_licence_notices_are_offered(app, server):
    app.sign_in()

    app.settings()
    link = app.page.get_by_role("menuitem", name="Licences").get_attribute("href")
    notices = app.page.request.get(urllib.parse.urljoin(server.url, link))

    assert "react 19" in notices.text()


def test_a_path_that_is_no_page_says_so(app, server):
    app.sign_in()

    app.open("nothing-here")

    app.heading("No such page")
    app.check("no-such-page")
