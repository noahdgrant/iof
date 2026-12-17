"""What the flag list of the web application shows of each flag's devices and of its last
change (design/ui.md, "The flag list")."""
import datetime
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, VIEWER
from server import CONFIRMED, ON_TRIAL, REVERTED

# A visible page reads again every ten seconds.
SOON = 30_000


@pytest.fixture
def app(page, server, shot, watch, axe):
    return App(page, server, shot, watch, axe)


def bar(app, name):
    """The state of the flag's devices, which is a picture with its counts in words."""
    return app.row(name).get_by_role("img")


def counting(request):
    """Whether a request asks for the list's counts."""
    return "counts=true" in urllib.parse.urlsplit(request.url).query


def hold_counts(app):
    """Keeps each request for counts from now on waiting, in the list this answers."""
    held = []
    app.page.route(lambda url: "counts=true" in url, lambda route: held.append(route))
    return held


def let_go(app, held):
    for route in held:
        route.continue_()
    app.page.unroute_all()


def waits_for(app, held, number):
    for _ in range(500):
        if len(held) >= number:
            return
        app.page.wait_for_timeout(20)
    raise AssertionError(f"{len(held)} requests for counts, not {number}")


def test_each_flag_shows_its_devices_and_last_change_from_one_read_of_the_page(app, seeded):
    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    for number in range(8):
        seeded.check_in(f"pump-{number}", ["new-ui"], {"new-ui": CONFIRMED} if number < 5 else {})
    seeded.check_in("pump-9", ["new-ui"], {"new-ui": REVERTED})
    seeded.api("POST", "/v1/flags", {"name": "unused"})
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    app.sign_in()

    expect(bar(app, "new-ui")).to_have_attribute(
        "aria-label", "6 confirmed, 1 on trial, 3 not yet reported, 1 reverted"
    )
    # Under the bar: how many it is on for, then those on trial and those that reverted it.
    expect(app.row("new-ui")).to_contain_text(re.compile(r"\d+ devices · 1 on trial · 1 reverted"))
    expect(bar(app, "fast-boot")).to_have_attribute("aria-label", "1 reverted")
    expect(bar(app, "unused")).to_have_attribute("aria-label", "On no devices")
    expect(app.row("unused")).to_contain_text("0 devices")
    for name in ["new-ui", "fast-boot", "unused"]:
        last = seeded.api("GET", f"/v1/change-log?flag={name}&sort=-id&limit=1")["entries"][0]["at"]
        shown = app.row(name).locator("time").get_attribute("datetime")
        assert datetime.datetime.fromisoformat(shown).timestamp() * 1000 == last
    # Not one for each flag: a page of fifty would ask a hundred.
    assert not [url for url in asked if re.search(r"/api/v1/(change-log|flags/)", url)]
    app.check("devices")


def test_a_devices_report_and_anothers_change_reach_an_open_list(app, seeded):
    app.sign_in()
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 1 on trial")

    seeded.check_in("sensor-3", ["new-ui"], {"new-ui": ON_TRIAL})
    seeded.api("PUT", "/v1/flags/fast-boot/disable")

    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 2 on trial", timeout=SOON)
    expect(app.row("fast-boot")).to_contain_text("Disabled", timeout=SOON)


def test_neither_the_list_nor_a_change_waits_for_the_counts(app, seeded):
    app.sign_in()
    held = hold_counts(app)

    app.page.reload()
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "Counting devices")
    expect(app.row("new-ui")).to_contain_text("…")

    app.page.get_by_role("switch", name="new-ui on", exact=True).click()
    app.confirm("Disable")
    expect(app.row("new-ui")).to_contain_text("Disabled")

    let_go(app, held)
    # Disabled, and both devices run it until they check in.
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 1 on trial")
    expect(app.row("new-ui")).to_contain_text("2 still on")
    app.settle()


def test_a_person_limited_to_a_group_sees_their_devices_and_no_last_change(app, seeded):
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})

    # Not sensor-2, which confirmed it and is in no group.
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 on trial")
    expect(app.row("new-ui").locator("time")).to_have_count(0)
    app.settle()
    app.check("limited")


def test_a_person_who_may_not_read_devices_is_shown_and_asks_for_no_counts(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set"]})
    app.sign_in(VIEWER)
    app.settle()
    asked = []
    app.page.on("request", lambda request: asked.append(counting(request)))

    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})

    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    app.settle()
    expect(app.page.locator("tbody").get_by_role("img")).to_have_count(0)
    assert asked and not any(asked)


def test_another_projects_flag_of_the_same_name_never_shows_these_counts(app, seeded):
    seeded.api("POST", "/v1/projects", {"name": "barn"})
    seeded.api("POST", "/v1/flags", {"name": "new-ui"}, project="barn")

    def switch_to(project):
        app.page.get_by_role("navigation", name="Project").get_by_role("button").click()
        app.page.get_by_role("menuitem", name=project).click()

    app.sign_in()
    app.install_admin(ADMIN)
    # A page that reads no flags, so the list of the first project is not at hand below.
    app.open("teams")
    app.heading("Teams")
    switch_to("barn")
    expect(app.names()).to_have_text(["new-ui"])
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "On no devices")
    held = hold_counts(app)

    switch_to("default")

    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    waits_for(app, held, 1)
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "Counting devices")
    let_go(app, held)
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 1 on trial")


def test_a_rollout_just_raised_is_not_rolled_out_by_the_counts_before_it(app, seeded):
    seeded.check_in("sensor-1", ["new-ui"], {"new-ui": CONFIRMED})
    seeded.check_in("sensor-2", ["new-ui"], {})
    app.sign_in()
    # Every device it is on for, the one in the lab, has confirmed it.
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed")
    held = hold_counts(app)

    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    expect(app.row("new-ui")).to_contain_text("All devices", timeout=SOON)
    waits_for(app, held, 1)
    expect(app.row("new-ui")).not_to_contain_text("Rolled out")

    let_go(app, held)
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 1 not yet reported", timeout=SOON)
    expect(app.row("new-ui")).not_to_contain_text("Rolled out")
    seeded.check_in("sensor-2", ["new-ui"], {"new-ui": CONFIRMED})
    expect(app.row("new-ui")).to_contain_text("Rolled out", timeout=SOON)


def test_counts_nobody_waits_for_any_more_are_given_up(app, seeded):
    app.sign_in()
    app.settle()
    held = hold_counts(app)
    given_up = []
    app.page.on("requestfailed", lambda request: given_up.append(request) if counting(request) else None)

    app.page.get_by_label("Search").fill("boot")
    waits_for(app, held, 1)
    app.page.get_by_label("Search").fill("new")
    waits_for(app, held, 2)

    for _ in range(100):
        if given_up:
            break
        app.page.wait_for_timeout(20)
    assert [request.failure for request in given_up] == ["net::ERR_ABORTED"]
    let_go(app, held)
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 1 on trial")
    app.settle()


def test_devices_that_could_not_be_counted_are_said_to_be(app, seeded):
    app.sign_in()
    app.settle()
    asked = []
    app.page.on("request", lambda request: asked.append(request.url) if counting(request) else None)
    app.page.reload()
    app.settle()
    url = asked[-1]
    app.watch.expect_refusal(url, 503)
    app.page.route(url, lambda route: route.fulfill(status=503, json={"error": "the count took too long"}))

    app.page.reload()

    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "Devices not counted")
    expect(app.row("new-ui")).to_contain_text("Not counted")
    expect(app.page.get_by_role("alert")).to_contain_text("the count took too long")
    app.settle()
    app.page.unroute_all()


def test_the_switch_is_for_those_who_may_change_the_flag_for_every_device(app, seeded):
    seeded.api("PUT", "/v1/flags/fast-boot/settings/all", {"value": "on"})
    app.sign_in(VIEWER)
    seeded.api("PUT", f"/v1/flags/new-ui/owners/person/{app.id_of(VIEWER)}")
    switch = app.page.get_by_role("switch")

    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.listed()
    for name in ["new-ui on", "fast-boot on"]:
        expect(switch.and_(app.page.get_by_label(name, exact=True))).to_be_disabled()

    app.limit(VIEWER, {"role": "operator", "groups": None, "own_flags": True})
    app.listed()
    expect(switch.and_(app.page.get_by_label("new-ui on", exact=True))).to_be_enabled()
    expect(switch.and_(app.page.get_by_label("fast-boot on", exact=True))).to_be_disabled()


@pytest.mark.changes("POST /v1/flag-limits/narrowing")
def test_the_flags_chosen_have_their_limits_narrowed_after_the_counts_are_shown(app, seeded):
    """IOF-371 to IOF-373: the list narrows the flags chosen in it, and says first what that
    does to each flag and its devices."""
    seeded.api("POST", "/v1/flags", {"name": "old-only", "limits": {"firmware": [{"max": "1.9.9"}]}})
    app.sign_in()
    app.page.get_by_label("Choose new-ui", exact=True).check()
    app.page.get_by_label("Choose old-only", exact=True).check()
    chosen = app.page.get_by_role("group", name="Chosen flags")
    expect(chosen).to_contain_text("2 flags chosen")

    app.button("Narrow limits").click()
    dialog = app.dialog()
    expect(dialog).to_contain_text("Narrow the limits of 2 flags")
    dialog.get_by_role("button", name="Add firmware").click()
    dialog.get_by_label("Kind").select_option("range")
    # One flag left nowhere to run refuses the whole change before anything is changed.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flag-limits/narrowing/preview", 409)
    dialog.get_by_label("Lowest").fill("2.0.0")
    expect(dialog.get_by_role("alert")).to_contain_text('"old-only" would leave it no firmware version')
    expect(dialog.get_by_role("button", name="Narrow")).to_be_disabled()
    app.button("Cancel").click()

    app.page.get_by_label("Choose old-only", exact=True).uncheck()
    app.page.get_by_label("Choose fast-boot", exact=True).check()
    app.button("Narrow limits").click()
    dialog.get_by_role("button", name="Add firmware").click()
    dialog.get_by_label("Kind").select_option("range")
    dialog.get_by_label("Lowest").fill("2.0.0")
    outcome = dialog.get_by_role("list", name="What it does to each flag")
    # sensor-1, in lab, has new-ui on and runs firmware 1.4.0.
    expect(outcome).to_contain_text("new-ui: no limits becomes firmware 2.0.0 and later.")
    expect(outcome).to_contain_text("Turns it off for 1 device and on for none at its next check-in.")
    expect(outcome).to_contain_text("fast-boot: no limits becomes firmware 2.0.0 and later. No device changes")
    app.check("narrow-limits")
    app.confirm("Narrow")
    expect(chosen).to_have_count(0)

    for name in ["new-ui", "fast-boot"]:
        assert seeded.api("GET", f"/v1/flags/{name}")["limits"] == {"firmware": [{"min": "2.0.0"}], "hardware": []}
    by, logged = app.logged("narrow_limits")
    assert (by, logged["flags"]) == ("Ada Admin", ["fast-boot", "new-ui"])


def test_only_those_who_may_narrow_a_flag_s_limits_can_choose_it(app, seeded):
    app.sign_in(VIEWER)
    seeded.api("PUT", f"/v1/flags/new-ui/owners/person/{app.id_of(VIEWER)}")
    boxes = app.page.get_by_role("checkbox")

    app.listed()
    expect(boxes).to_have_count(0)

    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.listed()
    expect(boxes).to_have_count(0)

    app.limit(VIEWER, {"role": "operator", "groups": None, "own_flags": True})
    app.listed()
    expect(app.page.get_by_label("Choose new-ui", exact=True)).to_be_enabled()
    expect(app.page.get_by_label("Choose fast-boot", exact=True)).to_be_disabled()
