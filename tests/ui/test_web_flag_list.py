"""What the flag list of the web application shows of each flag's devices and of its last
change (design/ui.md, "The flag list")."""
import datetime
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import VIEWER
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
    expect(app.row("new-ui")).to_contain_text("1 reverted")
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
    seeded.api("PUT", "/v1/flags/fast-boot/kill")

    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "1 confirmed, 2 on trial", timeout=SOON)
    expect(app.row("fast-boot")).to_contain_text("Disabled", timeout=SOON)


def test_neither_the_list_nor_a_change_waits_for_the_counts(app, seeded):
    app.sign_in()
    held = []
    app.page.route(lambda url: "counts=true" in url, lambda route: held.append(route))

    app.page.reload()
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    expect(bar(app, "new-ui")).to_have_attribute("aria-label", "Counting devices")
    expect(app.row("new-ui")).to_contain_text("…")

    app.page.get_by_role("switch", name="new-ui on", exact=True).click()
    app.confirm("Disable")
    expect(app.row("new-ui")).to_contain_text("Disabled")

    for route in held:
        route.continue_()
    app.page.unroute_all()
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
