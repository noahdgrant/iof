"""Freezing a flag and unfreezing it in the web application (design/freezing.md), from the
flag list and from the flag's page: what each confirmation counts, what the change log then
says, and who is offered it."""
import re

import pytest
from playwright.sync_api import expect

from app import App
from people import VIEWER

KEEPS = "The devices that have it keep it. No other device gets it until it is unfrozen, whatever its settings say."


class Freezing(App):
    def open_flag(self, name, **options):
        self.sign_in(path=f"flags/{name}", heading=name, **options)

    def rule(self, title):
        heading = self.page.get_by_role("heading", level=3, name=title, exact=True)
        return self.page.get_by_role("main").locator("ol > li").filter(has=heading)

    def badge(self):
        return self.page.get_by_role("main").locator("header").get_by_text("Frozen", exact=True)

    def entries(self, action):
        return self.server.api("GET", f"/v1/change-log?action={action}")["entries"]

    def frozen(self, name):
        return self.server.api("GET", f"/v1/flags/{name}")["frozen"] is not None


@pytest.fixture
def app(page, server, shot, watch, axe):
    return Freezing(page, server, shot, watch, axe)


@pytest.fixture
def fleet(seeded):
    """new-ui is on sensor-1 by its group, and now its settings are for every device: sensor-2
    to sensor-4 have yet to be sent a flag set with it on."""
    for number in (3, 4):
        seeded.check_in(f"sensor-{number}", ["new-ui"], {})
    seeded.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "off"})
    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    return seeded


@pytest.mark.changes("PUT /v1/flags/{name}/freeze", "DELETE /v1/flags/{name}/freeze")
def test_a_flag_is_frozen_and_unfrozen_from_its_page(app, fleet):
    app.open_flag("new-ui")
    expect(app.badge()).to_have_count(0)
    expect(app.rule("Frozen")).to_contain_text("Not in use")

    app.button("Freeze").click()
    expect(app.dialog()).to_contain_text(KEEPS)
    expect(app.dialog()).to_contain_text("1 device keeps it")
    expect(app.dialog()).to_contain_text("3 devices don't get it")
    app.check("freeze")
    app.dialog().get_by_role("button", name="Cancel").click()
    assert not app.frozen("new-ui")
    app.button("Freeze").click()
    app.confirm("Freeze")

    assert app.logged("freeze_flag") == ("Ada Admin", {"flag": "new-ui", "devices": 1})
    expect(app.badge()).to_be_visible()
    expect(app.button("Unfreeze")).to_be_focused()
    expect(app.rule("Frozen")).to_contain_text("On for 1 device that had it")
    expect(app.rule("Frozen")).to_contain_text("Frozen by Ada Admin, just now.")
    expect(app.rule("All devices")).to_contain_text("Not in use")
    expect(app.page.get_by_role("list", name="History", exact=True)).to_contain_text(
        "froze the flag on the 1 device that has it"
    )
    app.check("frozen")

    # sensor-1 has the flag by the freeze alone, and the others by the settings alone.
    app.button("Unfreeze").click()
    expect(app.dialog()).to_contain_text("Its settings decide what each device gets again: All devices, not lab.")
    expect(app.dialog()).to_contain_text("1 device turned off")
    expect(app.dialog()).to_contain_text("3 devices turned on")
    app.check("unfreeze")
    app.confirm("Unfreeze")

    assert app.logged("unfreeze_flag") == ("Ada Admin", {"flag": "new-ui"})
    assert (len(app.entries("freeze_flag")), len(app.entries("unfreeze_flag"))) == (1, 1)
    expect(app.badge()).to_have_count(0)
    expect(app.button("Freeze")).to_be_focused()
    expect(app.rule("All devices")).not_to_contain_text("Not in use")


@pytest.mark.changes("PUT /v1/flags/{name}/freeze", "DELETE /v1/flags/{name}/freeze")
def test_a_flag_is_frozen_and_unfrozen_from_the_list(app, fleet):
    app.sign_in()
    expect(app.button("Freeze new-ui")).to_be_visible()
    # It is on for nobody, so there is nothing to keep.
    expect(app.button("Freeze fast-boot")).to_have_count(0)

    app.button("Freeze new-ui").click()
    expect(app.dialog()).to_contain_text("1 device keeps it")
    app.confirm("Freeze")

    assert app.logged("freeze_flag") == ("Ada Admin", {"flag": "new-ui", "devices": 1})
    expect(app.button("Unfreeze new-ui")).to_be_focused()
    expect(app.row("new-ui")).to_contain_text("Frozen")
    expect(app.row("new-ui")).to_contain_text("Only devices that had it")
    expect(app.row("new-ui").locator("svg.lucide-snowflake")).to_have_count(1)
    expect(app.row("fast-boot")).not_to_contain_text("Frozen")
    app.check("frozen-list")

    app.page.get_by_role("combobox", name="Status").select_option("Frozen")
    expect(app.names()).to_have_text(["new-ui"])
    expect(app.page).to_have_url(re.compile("frozen=true"))
    app.settle()

    app.button("Unfreeze new-ui").click()
    expect(app.dialog()).to_contain_text("1 device turned off")
    app.confirm("Unfreeze")
    assert app.logged("unfreeze_flag") == ("Ada Admin", {"flag": "new-ui"})
    expect(app.names()).to_have_count(0)
    app.check("none-frozen")


def test_a_freeze_says_which_devices_it_holds_on_against_the_settings(app, seeded):
    seeded.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "off"})
    seeded.api("PUT", "/v1/flags/new-ui/settings/devices/sensor-9", {"value": "on"})
    app.open_flag("new-ui")

    app.button("Freeze").click()

    expect(app.dialog()).to_contain_text("1 device keeps it")
    expect(app.dialog()).to_contain_text("1 of them would be turned off by the settings")
    app.check("freeze-against-settings")
    app.confirm("Freeze")
    expect(app.rule("Frozen")).to_contain_text("On for 1 device that had it")


def test_a_frozen_flags_settings_wait_until_it_is_unfrozen(app, fleet):
    fleet.api("PUT", "/v1/flags/new-ui/freeze")
    app.open_flag("new-ui")

    app.rule("All devices").get_by_role("button", name="Turn off", exact=True).click()
    expect(app.dialog()).to_contain_text("The flag is frozen, so this does nothing until it is unfrozen.")
    expect(app.dialog()).not_to_contain_text("next check-in")
    app.check("setting-waits")
    app.confirm("Turn off")

    assert app.logged("set_setting")[1]["value"] == "off"
    expect(app.rule("Frozen")).to_contain_text("On for 1 device that had it")
    assert app.frozen("new-ui")


def test_disabling_closing_and_enabling_say_what_becomes_of_a_freeze(app, fleet):
    fleet.api("PUT", "/v1/flags/new-ui/freeze")
    app.open_flag("new-ui")

    app.button("Close").click()
    app.dialog().get_by_label("Keep the behaviour").check()
    expect(app.dialog()).to_contain_text("It is frozen, and closing it ends the freeze.")
    app.settle()
    app.dialog().get_by_role("button", name="Cancel").click()

    app.button("Disable").click()
    app.confirm("Disable")
    expect(app.rule("Disabled")).to_contain_text("Disabled by Ada Admin")
    expect(app.rule("Frozen")).to_contain_text("Not in use")
    expect(app.badge()).to_be_visible()
    app.button("Unfreeze").click()
    expect(app.dialog()).to_contain_text("It is disabled, so it stays off until it is enabled.")
    expect(app.dialog()).to_contain_text("No device changes at its next check-in.")
    app.settle()
    app.dialog().get_by_role("button", name="Cancel").click()

    app.button("Enable").click()
    expect(app.dialog()).to_contain_text("ends its freeze")
    app.confirm("Enable")
    assert app.logged("enable_flag")[1]["unfrozen"] is True
    expect(app.badge()).to_have_count(0)


def test_people_are_offered_a_freeze_as_their_access_allows(app, fleet):
    roles = {
        "stopper": ["flags.disable", "devices.read"],
        "setter": ["flags.set", "flags.set-all"],
    }
    for name, permissions in roles.items():
        fleet.api("POST", "/v1/roles", {"name": name, "permissions": permissions})
    app.sign_in(VIEWER)

    # Who may freeze, and who may unfreeze.
    everyone = [
        ({"role": "viewer"}, False, False),
        ({"role": "stopper"}, True, False),
        ({"role": "setter"}, False, True),
        ({"role": "operator", "groups": ["lab"]}, False, False),
        ({"role": "operator", "own_flags": True}, False, False),
    ]
    for frozen in (False, True):
        if frozen:
            fleet.api("PUT", "/v1/flags/new-ui/freeze")
        for access, freezes, unfreezes in everyone:
            app.limit(VIEWER, {"groups": None, "own_flags": False, **access})
            for path, name in (("flags", " new-ui"), ("flags/new-ui", "")):
                app.open(path)
                if name:
                    app.listed()
                else:
                    app.heading("new-ui")
                    app.settle()
                expect(app.button(f"Freeze{name}")).to_have_count(int(freezes and not frozen))
                expect(app.button(f"Unfreeze{name}")).to_have_count(int(unfreezes and frozen))


def test_a_person_who_cannot_see_devices_freezes_without_numbers(app, fleet):
    fleet.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.disable"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    app.listed()

    app.button("Freeze new-ui").click()
    expect(app.dialog()).to_contain_text(KEEPS)
    expect(app.dialog()).to_contain_text("You can't see devices, so there are no numbers to show.")
    app.confirm("Freeze")

    assert app.logged("freeze_flag")[0] == "Vic Viewer"
    expect(app.row("new-ui")).to_contain_text("Frozen")
    # Ending it needs the permission to set the flag for all devices.
    expect(app.button("Unfreeze new-ui")).to_have_count(0)


def test_a_device_says_why_a_frozen_flag_is_on_or_off(app, fleet):
    fleet.api("PUT", "/v1/flags/new-ui/freeze")
    app.sign_in(path="devices/sensor-1", heading="sensor-1")
    expect(app.page.get_by_role("main")).to_contain_text("The flag is frozen, and the device keeps it")
    app.open("devices/sensor-2")
    app.heading("sensor-2")
    expect(app.page.get_by_role("main")).to_contain_text("The flag is frozen, and the device did not have it")
