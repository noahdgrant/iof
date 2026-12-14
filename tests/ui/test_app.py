"""The web application served from / (design/ui.md): sign-in, the shell, the themes, the
flag list and a flag's page. Every page it reaches is checked for accessibility in both
themes (IOF-322), and, as in every test here, fails on a request to another host."""
import datetime
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, NOBODY, VIEWER
from server import Server


class Flags(App):
    """The flag list's own controls."""

    def switch(self, name):
        """The switch that turns the flag on or off in the list."""
        return self.page.get_by_role("switch", name=f"{name} on", exact=True)

    def choose_status(self, value):
        self.page.get_by_label("Status", exact=True).select_option(value)


@pytest.fixture
def app(page, server, shot, watch, axe):
    return Flags(page, server, shot, watch, axe)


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
    searched = f"{app.server.url}/api/v1/flags?limit=50&q=boot&state=active"
    counts = f"{searched}&counts=true"
    for url in [searched, counts]:
        app.watch.expect_refusal(url, 401)

    app.page.get_by_label("Search").fill("boot")

    app.heading("Sign in")
    app.follow_sign_in()
    expect(app.names()).to_have_text(["fast-boot"])
    expect(app.page.get_by_label("Search")).to_have_value("boot")


def test_a_person_sent_to_sign_in_sees_no_failure_on_the_way(app, server):
    # The page notes each heading it shows, since a page being left cannot be asked.
    app.page.add_init_script(
        """new MutationObserver(() => {
            for (const { textContent } of document.querySelectorAll("h1"))
                sessionStorage.headings = `${sessionStorage.headings ?? ""}${textContent};`;
        }).observe(document, { childList: true, subtree: true });"""
    )
    # The sign-in page is held back, so there is time to show one before it.
    held = []
    app.page.route("**/sign-in?*", lambda route: held.append(route))

    app.page.goto(f"{server.url}/flags")
    while not held:
        app.page.wait_for_timeout(20)
    app.page.wait_for_timeout(200)
    held[0].continue_()

    app.heading("Sign in")
    app.settle()
    headings = app.page.evaluate("sessionStorage.headings").split(";")
    assert set(headings) == {"Sign in", ""}


def test_a_sign_in_that_fails_says_why_and_can_be_tried_again(app, seeded):
    app.server.provider.person = ADMIN
    main = app.page.get_by_role("main")

    # The provider sends the browser back with its refusal, whose words are anyone's.
    app.page.context.add_cookies([{"name": "iof_return", "value": "%2Fflags%3Fq%3Dboot", "url": app.server.url}])
    app.open("callback?error=call+555+for+help&state=s")

    app.heading("Sign in")
    expect(main.get_by_role("alert")).to_have_text("The identity provider refused the sign-in.")
    expect(main).not_to_contain_text("555")
    app.check("sign-in-refused")

    app.follow_sign_in()
    app.heading("Flags")
    expect(app.names()).to_have_text(["fast-boot"])
    assert app.page.url == f"{app.server.url}/flags?q=boot"


def test_each_way_a_sign_in_fails_has_its_own_words(app, server):
    alert = app.page.get_by_role("main").get_by_role("alert")
    state = {"name": "iof_sign_in", "value": "s", "url": server.url}

    app.open("callback")
    expect(alert).to_have_text("The identity provider sent you back without an answer.")
    app.open("callback?code=c&state=s")
    expect(alert).to_have_text("That sign-in was not begun in this browser.")
    app.settle()
    app.page.context.add_cookies([state])
    app.open("callback?code=c&state=s")
    expect(alert).to_have_text("That sign-in has expired or was already used.")

    # A sign-in begun here, whose code the provider never gave.
    begun = app.page.request.get(f"{server.url}/sign-in/start", max_redirects=0).headers["location"]
    asked = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(begun).query))
    app.open(f"callback?code=c&state={asked['state']}")
    expect(alert).to_have_text("The identity provider's answer could not be checked. The server's log says why.")


def test_a_provider_out_of_reach_is_said_on_the_sign_in_page(app, server):
    app.open("sign-in")
    server.provider.close()

    app.follow_sign_in()

    alert = app.page.get_by_role("main").get_by_role("alert")
    expect(alert).to_have_text("The server could not reach the identity provider. Its log says why.")
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()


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
    app.server.api("PUT", "/v1/flags/fast-boot/disable")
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
    expect(app.shown()).to_have_text("3 of 3 active flags")
    app.check("flags")


def test_long_names_and_descriptions_are_cut_to_fit_at_1280_pixels(app, server):
    long = "A description that goes on well past the room its cell has " * 4
    name = "a-flag-with-a-name-" + "that-is-long-" * 3 + "indeed"
    server.api("POST", "/v1/flags", {"name": name, "description": long})
    for group in ["greenhouses-in-the-north", "greenhouses-in-the-south", "bench-devices"]:
        server.api("POST", "/v1/groups", {"name": group})
        server.api("PUT", f"/v1/flags/{name}/settings/groups/{group}", {"value": "on"})
    server.api("PUT", f"/v1/flags/{name}/settings/all", {"value": "25%"})
    server.api("POST", "/v1/flags", {"name": "disabled-one", "description": long})
    server.api("PUT", "/v1/flags/disabled-one/disable")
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
    expect(pages.locator("[aria-current=page]")).to_have_text(["Flags"])
    # A page is a link or marked, so one not built is never a link that leads nowhere.
    entries, links = pages.get_by_role("listitem"), pages.get_by_role("link")
    expect(entries).to_have_count(links.count() + pages.locator("[aria-disabled=true]").count())
    for path in links.evaluate_all("links => links.map(link => link.pathname.slice(1))"):
        app.open(path)
        expect(app.page.get_by_role("heading", level=1)).not_to_have_text("No such page")
        expect(pages.locator("[aria-current=page]")).to_have_count(1)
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


def test_a_flag_is_retried_on_a_device_and_says_on_how_many(app, seeded):
    app.sign_in(path="flags/fast-boot", heading="fast-boot")
    dialog = app.dialog()
    retries = f"{app.server.url}/api/v1/flags/fast-boot/retries"
    app.watch.expect_lost(retries)
    app.page.route(retries, lambda route: route.abort())

    app.button("Retry on sensor-1").click()
    dialog.get_by_role("button", name="Retry").click()
    expect(dialog.get_by_role("alert")).to_contain_text("the change may have been made")
    app.page.unroute(retries)
    dialog.get_by_role("button", name="Retry").click()

    expect(dialog.get_by_role("status")).to_have_text("Retried on 1 device.")
    expect(dialog.get_by_role("button", name="Close")).to_be_focused()
    app.check("retried")
    app.confirm("Close")
    expect(app.page.get_by_role("main")).to_contain_text("Retry sent")


def test_teams_that_cannot_be_read_are_not_shown_as_none(app, seeded):
    url = f"{app.server.url}/api/v1/teams"
    app.watch.expect_refusal(url, 500)
    app.page.route(url, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))

    app.sign_in()
    expect(app.page.get_by_role("alert")).to_have_text("the database is gone")
    expect(app.names()).to_have_count(2)


def test_a_person_who_cannot_see_groups_names_the_one_they_set(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    app.settle()
    expect(app.page.get_by_role("navigation", name="Pages", exact=True)).not_to_contain_text("Stale flags")

    # The server refuses them the groups, so they are not asked for.
    app.open("flags/fast-boot")
    app.heading("fast-boot")
    app.settle()
    app.button("Add group").click()
    app.dialog().get_by_label("Group").fill("lab")
    app.confirm("Add group")

    assert app.logged("set_setting")[0] == "Vic Viewer"


def test_freezing_is_drawn_but_cannot_be_done_yet(app, seeded):
    app.sign_in()

    app.page.get_by_role("button", name="Freeze new-ui").click()

    dialog = app.page.get_by_role("dialog")
    expect(dialog).to_contain_text("The server can't freeze a flag yet")
    expect(dialog.get_by_role("button", name="Freeze")).to_be_disabled()
    app.check("freeze")


def test_a_flags_page_leads_to_the_groups_and_devices_it_names(app, seeded):
    app.server.api("PUT", "/v1/flags/fast-boot/settings/devices/sensor-2", {"value": "on"})
    app.sign_in()
    rules = app.page.get_by_role("list", name="Targeting rules", exact=True)

    app.page.get_by_role("link", name="new-ui", exact=True).click()
    app.heading("new-ui")
    app.settle()
    rules.get_by_role("link", name="lab", exact=True).click()
    app.heading("lab")
    app.settle()

    # A device set on its own, and one that reverted the flag.
    for device in ["sensor-2", "sensor-1"]:
        app.open("flags/fast-boot")
        app.heading("fast-boot")
        rules.get_by_role("link", name=device, exact=True).click()
        app.heading(device)
        app.settle()


def test_a_person_limited_to_a_group_has_a_flags_page_without_its_history(app, seeded):
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.open("flags/new-ui")

    # The log names devices and groups beyond their own, so the page does not ask for it.
    app.heading("new-ui")
    main = app.page.get_by_role("main")
    expect(main.get_by_role("link", name="lab", exact=True)).to_be_visible()
    app.settle()
    expect(main.get_by_role("heading", name="History")).to_have_count(0)


def test_a_flags_page_shows_its_rules(app, seeded):
    app.sign_in()

    app.page.get_by_role("link", name="new-ui", exact=True).click()

    app.heading("new-ui")
    expect(app.page.get_by_role("main")).to_contain_text("Targeting rules")
    expect(app.page.get_by_role("main")).to_contain_text("lab")
    app.settle()
    app.check("flag-page")


def test_the_flag_list_is_searched_filtered_and_sorted(app, seeded):
    app.server.api("PUT", "/v1/flags/fast-boot/disable")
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
    for name, outcome in [("kept-one", "kept"), ("gone-one", "dropped")]:
        app.server.api("POST", "/v1/flags", {"name": name})
        app.server.api("PUT", f"/v1/flags/{name}/state", {"state": outcome})
    app.choose_status("kept")
    expect(app.names()).to_have_text(["kept-one"])
    expect(app.row("kept-one")).to_contain_text("Older firmware gets it on")
    app.choose_status("dropped")
    expect(app.names()).to_have_text(["gone-one"])
    expect(app.row("gone-one")).to_contain_text("Older firmware gets it off")
    app.choose_status("all")
    expect(app.names()).to_have_text(["fast-boot", "gone-one", "kept-one", "new-ui", "zeta"])
    app.check("closed-ones-too")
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


def test_typing_a_search_does_not_draw_the_list_again(app, seeded):
    clock = app.page.clock
    clock.install(time=datetime.datetime(2030, 1, 1))
    app.sign_in()
    # The clock stands still, so typing is all that happens: no search and no polling.
    clock.pause_at(datetime.datetime(2030, 1, 2))
    app.settle()
    # A mark on what each cell holds, which is lost if the cell is drawn anew.
    parts = app.page.locator("thead th > *, tbody td > *")
    parts.evaluate_all("parts => parts.forEach(part => { part.marked = true; })")
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    app.page.get_by_label("Search").press_sequentially("boot")

    expect(app.names()).to_have_count(2)
    assert parts.evaluate_all("parts => parts.every(part => part.marked)")
    assert asked == []
    clock.run_for(1000)
    clock.resume()
    expect(app.names()).to_have_text(["fast-boot"])
    app.settle()


def test_a_search_still_waiting_keeps_the_filter_picked_after_it(app, seeded):
    app.server.api("POST", "/v1/flags", {"name": "boot-log"})
    app.server.api("PUT", "/v1/flags/fast-boot/disable")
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

    app.listed()
    assert app.page.url == f"{server.url}/flags"


def test_a_limited_person_with_a_role_only_in_another_project_goes_to_it(app, server):
    server.api("POST", "/v1/projects", {"name": "meters"})
    server.api("POST", "/v1/groups", {"name": "lab"}, project="meters")
    # Nia signs in with no role anywhere, and an admin of another project then gives one.
    app.watch.expect_refusal(f"{server.url}/api/v1/flags?limit=50&state=active")
    app.watch.expect_refusal(f"{server.url}/api/v1/teams")
    app.sign_in(NOBODY)
    nia = server.api("GET", "/v1/people")["people"][0]["id"]
    access = {"role": "viewer", "groups": ["lab"], "own_flags": True}
    server.api("PUT", f"/v1/people/{nia}/access", access, project="meters")

    app.open()

    app.listed()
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
    expect(app.shown()).to_have_text("50 of 60 active flags")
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

    app.sign_in(NOBODY)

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
    app.listed()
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


def test_the_page_has_an_icon_that_is_served(app, server):
    app.open("sign-in")
    app.heading("Sign in")

    icon = app.page.locator("link[rel=icon]").get_attribute("href")
    served = app.page.request.get(urllib.parse.urljoin(server.url, icon))

    assert served.headers["content-type"] == "image/x-icon"


def test_a_path_that_is_no_page_says_so(app, server):
    app.sign_in()

    app.open("nothing-here")

    app.heading("No such page")
    app.check("no-such-page")
