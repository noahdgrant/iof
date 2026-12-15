"""The devices that reverted a flag, at any scale (design/ui.md, "A flag's page"): what they
have in common on the flag's page, and every one of them on the Devices page."""
import pytest
from playwright.sync_api import expect

from app import App
from people import VIEWER
from server import CONFIRMED, FAILURE, LOST_CONTACT, RESET, REVERTED

RULE = "Devices that reverted it stay off"


class Reverts(App):
    """What a person does with a flag's reverted devices."""

    def open_flag(self, name, **options):
        self.sign_in(path=f"flags/{name}", heading=name, **options)

    def rule(self):
        heading = self.page.get_by_role("heading", level=3, name=RULE, exact=True)
        return self.page.get_by_role("main").locator("ol > li").filter(has=heading)

    def part(self, title):
        """The part of the breakdown under `title`: its values, each with its number."""
        return self.rule().get_by_role("region", name=title, exact=True).get_by_role("listitem")


@pytest.fixture
def app(page, server, shot, watch, axe):
    return Reverts(page, server, shot, watch, axe)


@pytest.fixture
def fleet(server):
    """60 devices that reverted fast-boot: 40 on firmware 2.1.0 that failed its check, 10 on
    2.0.0 that reset, 5 on 1.9.0 that lost contact and one failure each on five older versions.
    Ten lamps reverted new-ui only, and one pump confirmed fast-boot."""
    for name in ["fast-boot", "new-ui"]:
        server.api("POST", "/v1/flags", {"name": name})
    pumps = (
        [("2.1.0", "rev-c", FAILURE)] * 40
        + [("2.0.0", "rev-c", RESET)] * 10
        + [("1.9.0", "rev-b", LOST_CONTACT)] * 5
        + [(f"1.{minor}.0", "rev-b", FAILURE) for minor in range(4, 9)]
    )
    for number, (firmware, hardware, reason) in enumerate(pumps, start=1):
        server.check_in(f"pump-{number:03}", ["fast-boot"], {"fast-boot": REVERTED}, firmware=firmware, hardware=hardware, reason=reason)
    for number in range(1, 11):
        server.check_in(f"lamp-{number:02}", ["new-ui"], {"new-ui": REVERTED}, reason=FAILURE)
    server.check_in("pump-999", ["fast-boot"], {"fast-boot": CONFIRMED})
    return server


def test_a_flags_reverts_are_broken_down_by_cause(app, fleet):
    app.open_flag("fast-boot")
    rule = app.rule()

    expect(rule).to_contain_text("60 devices")
    expect(app.button("Retry all")).to_be_visible()
    expect(app.part("Why")).to_have_text(["Failed its check45", "Reset10", "Lost contact5"])
    # The most devices first, and those of the same number by version.
    expect(app.part("Firmware")).to_have_text(["2.1.0" + "40", "2.0.0" + "10", "1.9.0" + "5", "1.4.0" + "1", "4 other versions, 4 devices"])
    expect(app.part("Hardware")).to_have_text(["rev-c50", "rev-b10"])
    # The first few devices, each with its retry, and none of another flag's.
    devices = rule.locator("tbody tr")
    expect(devices).to_have_count(5)
    expect(devices.first).to_contain_text("pump-001")
    expect(devices.first).to_contain_text("Failed its check")
    expect(app.button("Retry on pump-001")).to_be_visible()
    expect(rule).not_to_contain_text("lamp-")
    app.check("breakdown")


def test_the_rest_are_on_the_devices_page_a_page_at_a_time(app, fleet):
    app.open_flag("fast-boot")

    app.rule().get_by_role("link", name="All 60 on the Devices page").click()
    app.heading("Devices")
    chip = app.page.get_by_role("search").get_by_text("Reverted:")
    expect(chip).to_have_text("Reverted: fast-boot")
    expect(app.shown()).to_have_text("50 of 60 devices")
    expect(app.names().first).to_have_text("pump-001")
    app.check("devices-of-a-flag")
    app.button("Next").click()
    expect(app.names()).to_have_text([f"pump-{number:03}" for number in range(51, 61)])

    # Clearing the filter shows every device, and leaves the focus in the search box.
    app.button("Clear the filter Reverted fast-boot").click()
    expect(app.shown()).to_have_text("50 of 71 devices")
    expect(app.page.get_by_label("Search")).to_be_focused()
    expect(chip).to_have_count(0)


def test_a_version_leads_to_its_devices(app, fleet):
    app.open_flag("fast-boot")

    app.rule().get_by_role("link", name="2.0.0", exact=True).click()
    app.heading("Devices")
    expect(app.page.get_by_label("Firmware", exact=True)).to_have_value("2.0.0")
    expect(app.names()).to_have_text([f"pump-{number:03}" for number in range(41, 51)])
    expect(app.page.get_by_role("search")).to_contain_text("Reverted: fast-boot")


def test_a_flag_no_device_reverted_shows_no_breakdown(app, fleet):
    fleet.api("POST", "/v1/flags", {"name": "quiet"})
    app.open_flag("quiet")

    expect(app.rule()).to_contain_text("Not in use")
    expect(app.rule().get_by_role("region")).to_have_count(0)


def test_a_person_limited_to_a_group_counts_only_its_devices(app, fleet):
    fleet.api("POST", "/v1/groups", {"name": "lab"})
    fleet.api("PUT", "/v1/groups/lab/devices", {"devices": ["pump-001", "pump-041", "pump-056"]})
    app.open_flag("fast-boot", person=VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})

    expect(app.part("Why")).to_have_text(["Failed its check2", "Reset1"])
    expect(app.part("Hardware")).to_have_text(["rev-c2", "rev-b1"])
    expect(app.rule().locator("tbody tr")).to_have_count(3)
    # All three are on the page, so it leads nowhere else.
    expect(app.rule().get_by_role("link", name="on the Devices page")).to_have_count(0)
    app.check("limited")
