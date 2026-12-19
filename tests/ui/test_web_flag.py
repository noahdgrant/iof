"""A flag's page of the web application (design/ui.md, "A flag's page", "Changes and
confirmation" and "Keeping pages current"): each change, from what its confirmation says it
reaches to its change log entry, and the page following its devices."""
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, VIEWER
from server import CONFIRMED, OFF, ON_TRIAL, REVERTED, Server


class FlagPage(App):
    """What a person does on a flag's page."""

    def open_flag(self, name, person=ADMIN):
        self.sign_in(person, path=f"flags/{name}", heading=name)

    def rule(self, title):
        """The rule under `title`, with its controls."""
        heading = self.page.get_by_role("heading", level=3, name=title, exact=True)
        return self.page.get_by_role("main").locator("ol > li").filter(has=heading)

    def region(self, name):
        return self.page.get_by_role("region", name=name, exact=True)

    def confirms(self, *says, off=False):
        """The open dialog says each of these before anything is made. With `off`, the change
        takes something away, so the focus starts on Cancel."""
        for text in says:
            expect(self.dialog()).to_contain_text(text)
        if off:
            expect(self.dialog().get_by_role("button", name="Cancel")).to_be_focused()

    def read_again(self):
        """The page reads the flag again, as it does when its tab is shown."""
        with self.page.expect_response(lambda answer: urllib.parse.urlsplit(answer.url).path.startswith("/api/v1/flags/")):
            self.page.evaluate("document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))")

    def made(self, action, detail, says=None):
        """The change is the latest of its `action` in the log, as the person's, and the
        page's history has it first, in the words `says`."""
        by, logged = self.logged(action)
        assert (by, {key: logged[key] for key in detail}) == ("Ada Admin", detail)
        if says:
            history = self.page.get_by_role("list", name="History", exact=True).get_by_role("listitem")
            expect(history.first).to_contain_text(f"Ada Admin {says}")


@pytest.fixture
def app(page, server, shot, watch, axe):
    return FlagPage(page, server, shot, watch, axe)


@pytest.mark.changes("POST /v1/flags")
def test_a_flag_is_created_from_the_list(app, seeded):
    app.sign_in()

    app.button("Create").click()
    app.dialog().get_by_label("Name").fill("new-ui")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags", 409)
    app.dialog().get_by_role("button", name="Create").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("new-ui")
    app.check("create-refused")
    app.dialog().get_by_label("Name").fill("dark-mode")
    app.dialog().get_by_label("Description").fill("Dim the display at night")
    app.confirm("Create")

    expect(app.row("dark-mode")).to_contain_text("Dim the display at night")
    app.made("create_flag", {"name": "dark-mode"})


def test_the_rules_stand_in_the_order_the_server_resolves_them(app, seeded):
    app.open_flag("new-ui")

    rules = app.page.get_by_role("main").get_by_role("heading", level=3)
    expect(rules).to_have_text(
        [
            "Standing exclusions",
            "Closed as dropped",
            "Disabled",
            "Unsupported devices",
            "Devices that reverted it stay off",
            "Closed as kept",
            "Frozen",
            "Individual devices",
            "Device groups",
            "All devices",
            "Otherwise off",
        ]
    )
    for unused in ["Closed as dropped", "Disabled", "Unsupported devices", "Closed as kept", "Frozen", "Individual devices", "All devices"]:
        expect(app.rule(unused)).to_contain_text("Not in use")
    expect(app.rule("Device groups")).not_to_contain_text("Not in use")
    expect(app.rule("Device groups")).to_contain_text("1 device in the group")


@pytest.mark.changes("PUT /v1/flags/{name}/disable", "DELETE /v1/flags/{name}/disable")
def test_a_flag_is_disabled_and_enabled(app, seeded):
    app.open_flag("new-ui")

    app.button("Disable").click()
    app.confirms("Off on every device, whatever its settings say.", "Turns it off for 1 device and on for none at its next check-in.", off=True)
    app.check("disable")
    app.dialog().get_by_role("button", name="Cancel").click()
    assert app.server.api("GET", "/v1/flags/new-ui")["disabled"] is None
    app.button("Disable").click()
    app.confirm("Disable")
    app.made("disable_flag", {"flag": "new-ui"}, says="disabled the flag")
    expect(app.rule("Disabled")).to_contain_text("Disabled by Ada Admin, just now.")
    app.check("disabled")

    app.button("Enable").click()
    app.confirms("clears every setting of the flag, so it stays off until you choose who gets it", "No device changes at its next check-in.", off=True)
    app.check("enable")
    app.confirm("Enable")
    app.made("enable_flag", {"flag": "new-ui"}, says="enabled the flag, which cleared its settings")
    expect(app.rule("Device groups")).to_contain_text("Not in use")


@pytest.mark.changes("PUT /v1/flags/{name}/settings/all")
def test_a_flag_is_set_for_all_devices(app, seeded):
    # No group decides for a device, so the setting for all devices decides for both.
    app.server.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "unset"})
    app.open_flag("new-ui")
    rule = app.rule("All devices")

    def button(name):
        return rule.get_by_role("button", name=name, exact=True)

    button("Turn on").click()
    app.confirms("The setting for all devices becomes on.", "Turns it on for 2 devices and off for none at their next check-in.")
    app.confirm("Turn on")
    app.made("set_setting", {"scope": "all", "value": "on"}, says="turned the flag on for all devices")

    button("Turn off").click()
    app.confirms("The setting for all devices becomes off.", "Turns it off for 2 devices and on for none", off=True)
    app.confirm("Turn off")
    app.made("set_setting", {"scope": "all", "value": "off"}, says="turned the flag off for all devices")

    button("Change the share of all devices, now 0%").click()
    share = app.dialog().get_by_label("Share of all devices, in percent")
    share.fill("2.5")
    expect(app.dialog().get_by_role("button", name="Set", exact=True)).to_be_disabled()
    app.dialog().get_by_role("button", name="50%", exact=True).click()
    expect(share).to_have_value("50")
    app.confirms("Picks 0 of the 2 remaining devices IoF knows now. About 50% of devices that check in later get it.", "No device changes at its next check-in.")
    # The flag's name and a device's decide its place: sensor-1 is under 60%, sensor-2 is not.
    share.fill("60")
    app.confirms("Picks 1 of the 2 remaining devices IoF knows now. About 60% of devices that check in later get it.", "Turns it on for 1 device and off for none at its next check-in.")
    expect(app.dialog()).not_to_contain_text("The rest")
    app.check("rollout")
    app.confirm("Set to 60%")
    app.made("set_setting", {"scope": "all", "value": "60%"}, says="set the flag to 60% of all devices")
    expect(rule).to_contain_text("Picks 1 of the 2 remaining devices IoF knows now. About 60% of devices that check in later get it.")

    button("Clear").click()
    app.confirms("so the rules below it decide", "Turns it off for 1 device and on for none at its next check-in.", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {"scope": "all", "value": "unset"}, says="cleared the setting of the flag for all devices")
    expect(rule).to_contain_text("No setting for all devices.")


@pytest.mark.changes("PUT /v1/flags/{name}/settings/groups/{group}")
def test_a_flag_is_set_for_a_group(app, seeded):
    app.server.api("POST", "/v1/groups", {"name": "field"})
    app.server.api("PUT", "/v1/groups/field/devices", {"devices": ["sensor-1", "sensor-2"]})
    app.open_flag("fast-boot")
    rule, dialog = app.rule("Device groups"), app.dialog()

    app.button("Add group").click()
    group = dialog.get_by_label("Group", exact=True)
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/fast-boot/preview", 404)
    group.fill("fiel")
    expect(dialog.get_by_role("alert")).to_contain_text("fiel")
    expect(dialog.get_by_role("button", name="Add group")).to_be_disabled()
    # fast-boot is off on both: sensor-1 reverted it and sensor-2 does not declare it.
    expect(dialog.get_by_role("option")).to_have_text(["field"])
    dialog.get_by_role("option", name="field").click()
    expect(group).to_have_value("field")
    expect(dialog.get_by_role("option")).to_have_count(0)
    expect(dialog).to_contain_text("No device changes at its next check-in.")
    dialog.get_by_label("A percentage").check()
    dialog.get_by_label("Share of the group, in percent").fill("50")
    app.confirms("Picks 1 of the 2 devices in the group IoF knows now. About 50% of devices that check in later get it.", "The rest of the group is left to their other groups, and is off unless one of them turns it on.")
    app.check("add-group")
    app.confirm("Add group")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "50%"}, says="set the flag to 50% of the group field")
    expect(rule).to_contain_text("the rest left to their other groups")
    expect(rule).to_contain_text("Picks 1 of the 2 devices in the group IoF knows now. About 50% of devices that check in later get it.")

    app.button("Add group").click()
    group.fill("field")
    expect(dialog.get_by_role("alert")).to_have_text("The group field has a setting already.")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Percentage for group field").click()
    dialog.get_by_label("Share of group field, in percent").fill("10")
    app.confirms("On for 50% of group field now.", "Picks 0 of the 2 devices in the group IoF knows now. About 10%", "The rest of the group is left to their other groups, and is off unless one of them turns it on.")
    app.confirm("Set to 10%")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "10%"})

    switch = rule.get_by_role("switch", name="group field on", exact=True)
    switch.click()
    app.confirms("Off wins over another group's on.", "No device changes at its next check-in.", off=True)
    app.confirm("Turn off")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "off"}, says="turned the flag off for the group field")
    switch.click()
    app.confirms("No device changes at its next check-in.")
    app.confirm("Turn on")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "on"}, says="turned the flag on for the group field")

    app.button("Clear the setting of group field").click()
    app.confirms("No device changes at its next check-in.", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "unset"}, says="cleared the setting of the flag for the group field")
    expect(rule).to_contain_text("Not in use")


@pytest.mark.changes("PUT /v1/flags/{name}/settings/devices/{device}")
def test_a_flag_is_set_for_a_device(app, seeded):
    app.open_flag("new-ui")
    rule, dialog = app.rule("Individual devices"), app.dialog()

    app.button("Add device").click()
    dialog.get_by_label("Device ID").fill("sensor")
    expect(dialog.get_by_role("option")).to_have_text(["sensor-1", "sensor-2"])
    dialog.get_by_role("option", name="sensor-2").click()
    expect(dialog.get_by_label("Device ID")).to_have_value("sensor-2")
    dialog.get_by_label("off", exact=True).check()
    # sensor-2 has it off already.
    app.confirms("No device changes at its next check-in.")
    app.check("add-device")
    app.confirm("Add device")
    device = {"scope": "device", "device": "sensor-2"}
    app.made("set_setting", {**device, "value": "off"}, says="turned the flag off for the device sensor-2")

    switch = rule.get_by_role("switch", name="device sensor-2 on", exact=True)
    switch.click()
    app.confirms("Turns it on for 1 device and off for none at its next check-in.")
    app.confirm("Turn on")
    app.made("set_setting", {**device, "value": "on"}, says="turned the flag on for the device sensor-2")
    app.button("Clear the setting of device sensor-2").click()
    app.confirms("Turns it off for 1 device and on for none at its next check-in.", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {**device, "value": "unset"}, says="cleared the setting of the flag for the device sensor-2")


@pytest.mark.changes("POST /v1/flags/{name}/retries")
def test_a_flag_is_retried_on_one_device_and_on_all(app, seeded):
    for device in ["sensor-3", "sensor-4"]:
        app.server.check_in(device, ["fast-boot"], {"fast-boot": REVERTED})
    app.open_flag("fast-boot")
    health = app.region("Device health")
    expect(health).to_contain_text("Why devices reverted it: Reset 3")

    # Each device reads as the counts do: why, then its firmware and hardware, then when it checked in.
    row = app.rule("Devices that reverted it stay off").get_by_role("row").filter(has_text="sensor-3")
    expect(row).to_contain_text(re.compile(r"sensor-3\s*Reset\s*1\.4\.0\s*rev-b\s*checked in"))
    app.button("Retry on sensor-3").click()
    app.confirms("The device takes the flag on trial again.", "Turns it on trial again for 1 device at its next check-in.")
    app.dialog().get_by_role("button", name="Retry").click()
    expect(app.dialog().get_by_role("status")).to_have_text("Retried on 1 device.")
    app.confirm("Close")
    app.made("retry", {"flag": "fast-boot", "device": "sensor-3"}, says="retried the flag on sensor-3")

    app.button("Retry all").click()
    app.confirms("Each device that reverted it takes the flag on trial again.", "Turns it on trial again for 3 devices")
    app.dialog().get_by_role("button", name="Retry").click()
    expect(app.dialog().get_by_role("status")).to_have_text("Retried on 3 devices.")
    app.confirm("Close")
    app.made("retry", {"flag": "fast-boot", "device": None}, says="retried the flag on 3 devices")


@pytest.mark.changes("PUT /v1/flags/{name}/limits")
def test_a_flags_limits_are_set(app, seeded):
    app.open_flag("new-ui")
    rule, dialog = app.rule("Unsupported devices"), app.dialog()
    firmware = dialog.get_by_role("group")

    app.button("Edit limits").click()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    app.button("Add firmware").click()
    app.button("Add firmware").click()
    firmware.nth(0).get_by_label("Version").fill("1.3.0")
    firmware.nth(1).get_by_label("Kind").select_option("range")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/preview", 400)
    firmware.nth(1).get_by_label("Lowest").fill("newest")
    expect(dialog.get_by_role("alert")).to_contain_text("newest")
    firmware.nth(1).get_by_label("Lowest").fill("1.4.0")
    for at, revision in enumerate(["rev-b", "rev-c"], start=1):
        app.button("Add hardware revision").click()
        dialog.get_by_label(f"Hardware revision {at}", exact=True).fill(revision)
    app.confirms("The flag is off on every device these leave out", "No device changes at its next check-in.")
    app.check("limits")
    app.confirm("Save")
    limits = {"firmware": [{"exact": "1.3.0"}, {"min": "1.4.0"}], "hardware": ["rev-b", "rev-c"]}
    app.made("set_limits", {"flag": "new-ui", **limits}, says="changed the limits of the flag")
    expect(rule).to_contain_text("1.3.0, 1.4.0 and later")
    expect(rule).to_contain_text("rev-b, rev-c")

    # It starts with what is there, so taking one away keeps the rest.
    app.button("Edit limits").click()
    expect(firmware).to_have_count(2)
    app.button("Remove firmware 1").click()
    app.confirm("Save")
    app.made("set_limits", {"firmware": [{"min": "1.4.0"}], "hardware": ["rev-b", "rev-c"]})

    app.button("Edit limits").click()
    app.button("Remove firmware 1").click()
    app.button("Remove hardware revision 2").click()
    app.button("Remove hardware revision 1").click()
    app.confirms("With no limits, the flag works on every firmware version", "No device changes at its next check-in.")
    app.confirm("Save")
    app.made("set_limits", {"firmware": [], "hardware": []}, says="removed the limits of the flag")
    expect(rule).to_contain_text("Not in use")


@pytest.mark.changes("PUT /v1/flags/{name}/fields")
def test_a_flags_details_are_set(app, seeded):
    app.open_flag("new-ui")
    details, dialog = app.region("Details"), app.dialog()
    # With no flag fields, the section says where they are defined.
    expect(details).to_contain_text("The project has no flag fields. They are defined in Project settings.")
    expect(details.get_by_role("link", name="Project settings")).to_be_visible()
    app.check("no-details")
    details.get_by_role("button", name="Edit details").click()
    app.confirms("The project has no flag fields.")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_role("button", name="Cancel").click()

    for name in ["ticket", "area"]:
        app.server.api("POST", "/v1/fields", {"on": "flag", "name": name})
    app.page.reload()
    # Every flag field is listed, with No value for one the flag has not set.
    expect(details.locator("dt")).to_have_text(["area", "ticket"])
    expect(details.locator("dd")).to_have_text(["No value", "No value"])
    details.get_by_role("button", name="Edit details").click()
    expect(dialog.get_by_role("heading", name="Edit details")).to_be_visible()
    expect(dialog.get_by_role("link", name="Project settings")).to_be_visible()
    dialog.get_by_label("ticket").fill("FW-212")
    dialog.get_by_label("area").fill("display")
    app.check("edit-details")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"ticket": "FW-212", "area": "display"}}, says="set the fields of the flag to area = display, ticket = FW-212")
    expect(details.locator("dd")).to_have_text(["display", "FW-212"])
    app.check("details")

    # It starts with what is there, so changing one keeps the other.
    details.get_by_role("button", name="Edit details").click()
    expect(dialog.get_by_label("area")).to_have_value("display")
    dialog.get_by_label("ticket").fill("")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"area": "display"}})
    expect(details.locator("dd")).to_have_text(["display", "No value"])


def test_limits_start_from_the_flag_as_it_is_and_never_undo_anothers(app, seeded):
    app.open_flag("new-ui")
    dialog = app.dialog()
    hardware, save = dialog.get_by_label("Hardware revision 1", exact=True), dialog.get_by_role("button", name="Save")
    second = dialog.get_by_label("Hardware revision 2", exact=True)
    # The page has not read this yet.
    app.server.api("PUT", "/v1/flags/new-ui/limits", {"firmware": [], "hardware": ["rev-b"]})

    app.button("Edit limits").click()
    expect(hardware).to_have_value("rev-b")
    app.button("Add hardware revision").click()
    second.fill("rev-c")
    expect(save).to_be_enabled()

    app.server.api("PUT", "/v1/flags/new-ui/limits", {"firmware": [{"min": "1.4.0"}], "hardware": ["rev-b"]})
    app.read_again()
    expect(dialog.get_by_role("status")).to_contain_text("This has changed since you opened it.")
    expect(save).to_be_disabled()
    expect(hardware).to_have_value("rev-b")
    expect(second).to_have_value("rev-c")
    app.check("limits-changed")
    dialog.get_by_role("button", name="Reload").click()
    expect(hardware).to_have_value("rev-b")
    expect(dialog.get_by_label("Lowest")).to_have_value("1.4.0")
    expect(second).to_have_count(0)
    app.button("Add hardware revision").click()
    second.fill("rev-c")
    app.confirm("Save")
    app.made("set_limits", {"firmware": [{"min": "1.4.0"}], "hardware": ["rev-b", "rev-c"]})


def test_details_start_from_the_flag_as_it_is_and_never_undo_anothers(app, seeded):
    app.server.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    app.open_flag("new-ui")
    details, dialog = app.region("Details"), app.dialog()
    ticket, save = dialog.get_by_label("ticket"), dialog.get_by_role("button", name="Save")
    defined = app.server.api("GET", "/v1/fields")
    app.server.api("POST", "/v1/fields", {"on": "flag", "name": "area"})
    app.server.api("PUT", "/v1/flags/new-ui/fields", {"fields": {"area": "display"}})
    # The definitions are older than the flag, and lack the field it has a value of.
    app.page.route("**/api/v1/fields", lambda route: route.fulfill(json=defined))

    details.get_by_role("button", name="Edit details").click()
    expect(dialog.get_by_label("area")).to_have_value("display")
    ticket.fill("FW-1")

    app.server.api("PUT", "/v1/flags/new-ui/fields", {"fields": {"area": "radio"}})
    app.read_again()
    expect(dialog.get_by_role("status")).to_contain_text("This has changed since you opened it.")
    expect(save).to_be_disabled()
    expect(ticket).to_have_value("FW-1")
    dialog.get_by_role("button", name="Reload").click()
    expect(dialog.get_by_label("area")).to_have_value("radio")
    ticket.fill("FW-1")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"area": "radio", "ticket": "FW-1"}})


def test_a_change_that_was_made_is_not_then_called_refused(app, seeded):
    app.open_flag("fast-boot")
    app.button("Add group").click()
    app.dialog().get_by_label("Group", exact=True).fill("lab")
    app.confirms("No device changes at its next check-in.")
    # The counts come back long after the flag itself.
    held = []
    app.page.route("**/api/v1/flags/fast-boot/status", lambda route: held.append(route))

    app.dialog().get_by_role("button", name="Add group").click()
    expect(app.rule("Device groups")).to_contain_text("lab")

    expect(app.dialog()).to_be_visible()
    expect(app.dialog().get_by_role("alert")).to_have_count(0)
    while not held:
        app.page.wait_for_timeout(20)
    for route in held:
        route.continue_()
    expect(app.dialog()).to_have_count(0)


@pytest.mark.changes("PUT /v1/flags/{name}/owners/{kind}/{id}", "DELETE /v1/flags/{name}/owners/{kind}/{id}")
def test_a_flags_owners_are_added_and_removed(app, seeded):
    team = app.server.api("POST", "/v1/teams", {"name": "Displays"})["id"]
    app.server.api("POST", "/v1/teams", {"name": "Radio"})
    app.open_flag("new-ui")
    owners, dialog = app.region("Owners"), app.dialog()
    expect(owners.get_by_role("listitem")).to_have_text(["seed Key Remove"], use_inner_text=True)
    choices = dialog.get_by_role("radiogroup").get_by_role("radio")

    def pick(kind, typed, name):
        app.button("Add owner").click()
        dialog.get_by_label(kind, exact=True).first.check()
        dialog.get_by_label("Search").fill(typed)
        expect(choices).to_have_count(1)
        expect(dialog.get_by_role("button", name="Add")).to_be_disabled()
        dialog.get_by_role("radiogroup").get_by_text(name, exact=True).click()

    pick("Team", "disp", "Displays")
    app.check("add-owner")
    app.confirm("Add")
    app.made("add_owner", {"kind": "team", "id": team}, says="made the team Displays an owner of the flag")
    pick("Person", "ada", "Ada Admin")
    app.confirm("Add")
    app.made("add_owner", {"kind": "person"}, says="made the person Ada Admin an owner of the flag")
    pick("Key", "script", "ci-script")
    app.confirm("Add")
    app.made("add_owner", {"kind": "key"}, says="made the key ci-script an owner of the flag")
    expect(owners.get_by_role("listitem")).to_have_count(4)
    app.check("owners")

    # An owner is not offered again.
    app.button("Add owner").click()
    expect(choices).to_have_count(1)
    expect(dialog.get_by_role("radiogroup")).to_contain_text("Radio")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Remove Displays").click()
    app.confirms("no longer can", off=True)
    app.confirm("Remove")
    app.made("remove_owner", {"kind": "team", "id": team})
    for name in ["seed", "ci-script"]:
        app.button(f"Remove {name}").click()
        app.confirm("Remove")
        expect(app.button(f"Remove {name}")).to_have_count(0)
    app.button("Remove Ada Admin").click()
    app.confirms("The flag then has no owner.")
    app.confirm("Remove")
    expect(owners).to_contain_text("It has no owner.")


def test_people_are_never_offered_as_keys(app, seeded):
    # Or the first person would be left out as the key of the same ID, which owns it.
    app.server.api("DELETE", "/v1/flags/new-ui/owners/key/1")
    app.open_flag("new-ui")
    held = []
    app.page.route("**/api/v1/keys?*", lambda route: held.append(route))
    app.button("Add owner").click()
    people = app.dialog().get_by_role("radiogroup", name="Person")
    app.dialog().get_by_label("Person", exact=True).first.check()
    expect(people).to_contain_text("Ada Admin")

    app.dialog().get_by_label("Key", exact=True).first.check()
    keys = app.dialog().get_by_role("radiogroup", name="Key")
    expect(keys).to_be_visible()
    expect(keys.get_by_role("radio")).to_have_count(0)
    while not held:
        app.page.wait_for_timeout(20)
    for route in held:
        route.continue_()
    expect(keys).to_contain_text("ci-script")


def test_keys_past_a_page_that_can_own_nothing_are_not_said_to_be_none(app, seeded):
    for number in range(21):
        # One revoked is not looked for, and one of a connector owns nothing.
        kind = {"kind": "connector"} if number else {"kind": "operator", "role": "operator"}
        made = app.server.api("POST", "/v1/keys", {"name": f"a-{number:02}", **kind})
        if not number:
            app.server.api("DELETE", f"/v1/keys/{made['id']}")
    app.open_flag("new-ui")

    app.button("Add owner").click()
    app.dialog().get_by_label("Key", exact=True).first.check()

    keys = app.dialog().get_by_role("radiogroup", name="Key")
    expect(keys).to_contain_text("Search to find more.")
    expect(keys).not_to_contain_text("No keys")


def moved(state, before):
    """The detail of the log entry for closing or reopening `new-ui`, which two devices declare."""
    return {"flag": "new-ui", "state": state, "from": before, "devices": 2}


@pytest.mark.changes("PUT /v1/flags/{name}/state")
def test_a_flag_is_closed_either_way_and_reopened(app, seeded):
    app.open_flag("new-ui")
    dialog = app.dialog()

    app.button("Close").click()
    expect(dialog.get_by_role("button", name="Close", exact=True)).to_be_disabled()
    dialog.get_by_label("Keep the behaviour").check()
    app.confirms("1 more device turned on", "1 device still on trial", "2 devices still declare it", "It runs there with no automatic revert.")
    expect(dialog).not_to_contain_text("turned off")
    app.check("close-kept")
    app.confirm("Close as kept")
    app.made("set_state", moved("kept", "active"), says="closed the flag as kept")
    expect(app.region("Closed: kept")).to_contain_text("Older firmware gets it on until the device updates.")
    expect(app.region("Device health")).to_contain_text("The rules turn it on for 2 devices.")
    expect(app.rule("Closed as kept")).to_contain_text("On for every other device")
    for unused in ["Closed as dropped", "Device groups", "Otherwise off"]:
        expect(app.rule(unused)).to_contain_text("Not in use")
    app.check("kept")

    app.button("Reopen").click()
    app.confirms("1 device turned off", "Its settings decide what each device gets again, from its next check-in: lab.", off=True)
    expect(dialog).not_to_contain_text("turned on")
    app.check("reopen-kept")
    app.confirm("Reopen")
    app.made("set_state", moved("active", "kept"), says="reopened the flag")

    app.button("Close").click()
    dialog.get_by_label("Drop the behaviour").check()
    app.confirms("1 device turned off", "2 devices still declare it")
    app.check("close-dropped")
    app.confirm("Close as dropped")
    app.made("set_state", moved("dropped", "active"), says="closed the flag as dropped")
    expect(app.rule("Closed as dropped")).to_contain_text("Off for every device")
    for gone in ["Disable", "Add group", "Add device"]:
        expect(app.button(gone)).to_have_count(0)
    # What does not decide who gets it while it is closed can still change.
    for left in ["Add owner", "Edit limits"]:
        expect(app.button(left)).to_be_visible()
    app.check("dropped")

    app.button("Reopen").click()
    app.confirms("1 device turned on", off=True)
    expect(dialog).not_to_contain_text("turned off")
    app.check("reopen-dropped")
    app.confirm("Reopen")
    app.made("set_state", moved("active", "dropped"), says="reopened the flag")
    expect(app.rule("Device groups")).not_to_contain_text("Not in use")


def test_each_move_is_warned_of_with_every_count_of_devices(app, server):
    on = {"trial-1": (ON_TRIAL, "1.4.0")}
    on |= {f"unreported-{number}": (OFF, "1.3.0") for number in range(2)}
    on |= {f"reverted-{number}": (REVERTED, "1.2.0") for number in range(3)}
    on |= {f"confirmed-{number}": (CONFIRMED, "1.4.0") for number in range(4)}
    left_out = {f"left-out-{number}": (OFF, "1.4.0") for number in range(5)}
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    server.api("POST", "/v1/groups", {"name": "lab"})
    server.api("PUT", "/v1/groups/lab/devices", {"devices": list(on)})
    server.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "on"})
    for device, (state, firmware) in (on | left_out).items():
        server.check_in(device, ["new-ui"], {"new-ui": state}, firmware=firmware)
    app.open_flag("new-ui")
    dialog = app.dialog()

    def warns(*facts):
        """The dialog has these counts and no other, then the devices by firmware version."""
        shown = dialog.get_by_role("list").first.locator("> li > div > p:first-child")
        expect(shown).to_have_text([*facts, "15 devices still declare it"])
        versions = dialog.get_by_role("list", name="Devices by firmware version").get_by_role("listitem")
        expect(versions).to_have_text(["1.4.010", "1.3.02", "1.2.03"])

    unproven = ["3 devices reverted it", "1 device still on trial"]
    app.button("Close").click()
    dialog.get_by_label("Drop the behaviour").check()
    warns("7 devices turned off", *unproven, "2 devices on, not yet reported")
    app.check("close-dropped-counts")
    dialog.get_by_label("Keep the behaviour").check()
    warns("5 more devices turned on", *unproven, "2 devices on, not yet reported")
    app.check("close-kept-counts")
    app.confirm("Close as kept")

    app.button("Reopen").click()
    warns("5 devices turned off", *unproven, "7 devices on, not yet reported")
    app.check("reopen-kept-counts")
    dialog.get_by_role("button", name="Cancel").click()
    for state in ["active", "dropped"]:
        server.api("PUT", "/v1/flags/new-ui/state", {"state": state})
    app.read_again()
    expect(app.region("Closed: dropped")).to_be_visible()
    app.button("Reopen").click()
    warns("7 devices turned on", *unproven)
    app.check("reopen-dropped-counts")


def test_closing_as_kept_names_the_groups_set_off_that_it_turns_on(app, server):
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    groups = {"vip-devices": ["vip-0", "vip-1", "both"], "protected-channels": ["both", "protected-0"]}
    for group, devices in groups.items():
        server.api("POST", "/v1/groups", {"name": group})
        server.api("PUT", f"/v1/groups/{group}/devices", {"devices": devices})
        server.api("PUT", f"/v1/flags/new-ui/settings/groups/{group}", {"value": "off"})
    for device in ["vip-0", "vip-1", "both", "protected-0", "plain"]:
        server.check_in(device, ["new-ui"], {"new-ui": OFF})
    app.open_flag("new-ui")

    app.button("Close").click()
    app.dialog().get_by_label("Keep the behaviour").check()
    # A device in both groups is counted in each.
    app.confirms(
        "5 more devices turned on",
        "Turns it on for 5 devices, including 3 in vip-devices and 2 in protected-channels, which are set off, "
        "and 1 with no setting.",
    )
    app.check("close-kept-groups-set-off")


def test_a_disabled_flag_closed_as_kept_is_on_once_it_is_enabled(app, seeded):
    app.server.api("PUT", "/v1/flags/new-ui/disable")
    app.open_flag("new-ui")

    app.button("Close").click()
    app.dialog().get_by_label("Keep the behaviour").check()
    app.confirms("No device changes at its next check-in.", "asks for the flag, and gets it off.", "It is disabled, so it stays off until it is enabled.")
    app.check("close-disabled")
    app.confirm("Close as kept")
    expect(app.region("Closed: kept")).to_contain_text("Older firmware gets it off until the flag is enabled.")

    app.button("Enable").click()
    app.confirms("On again for every device that declares it", "Its settings are kept.")
    app.confirm("Enable")
    app.made("enable_flag", {"flag": "new-ui", "settings_kept": True, "settings_cleared": 0})
    expect(app.region("Device health")).to_contain_text("The rules turn it on for 2 devices.")


def test_enabling_a_flag_closed_as_kept_is_offered_to_who_may_turn_it_on(app, seeded):
    for method, path, body in [("PUT", "disable", None), ("PUT", "state", {"state": "kept"})]:
        app.server.api(method, f"/v1/flags/new-ui/{path}", *([body] if body else []))
    for name, permissions in {"disabler": ["flags.disable"], "both": ["flags.disable", "flags.set-all"]}.items():
        app.server.api("POST", "/v1/roles", {"name": name, "permissions": permissions})
    app.sign_in(VIEWER)
    for role, offered in [("disabler", False), ("both", True)]:
        app.limit(VIEWER, {"role": role, "groups": None, "own_flags": False})
        app.open("flags/new-ui")
        expect(app.region("Closed: kept")).to_be_visible()
        expect(app.button("Enable")).to_have_count(int(offered))
        app.open("flags?show=kept")
        expect(app.page.get_by_role("switch", name="new-ui on")).to_be_enabled(enabled=offered)
        app.settle()


def test_a_hook_that_denies_closing_as_kept_is_said_and_closing_as_dropped_is_not_asked(app, seeded):
    hook = {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"}
    app.server.api("POST", "/v1/decision-hooks", hook)
    app.open_flag("new-ui")
    dialog = app.dialog()

    app.button("Close").click()
    dialog.get_by_label("Keep the behaviour").check()
    app.confirms("1 more device turned on")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/state", 403)
    dialog.get_by_role("button", name="Close as kept").click()
    expect(dialog.get_by_role("alert")).to_contain_text("its rule for that is to deny")
    assert app.server.api("GET", "/v1/flags/new-ui")["state"] == "active"

    dialog.get_by_label("Drop the behaviour").check()
    app.confirm("Close as dropped")
    app.made("set_state", moved("dropped", "active"))


@pytest.mark.changes("DELETE /v1/flags/{name}")
def test_a_flag_made_by_mistake_is_deleted(app, seeded):
    app.server.api("POST", "/v1/flags", {"name": "oops"})
    app.open_flag("oops")
    dialog = app.dialog()

    app.button("Delete").click()
    app.confirms("Delete only a flag made by mistake.", "No device has ever declared it, so the name can be used again.", off=True)
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()
    expect(dialog.get_by_role("checkbox")).to_have_count(0)
    app.check("delete")
    dialog.get_by_label("Type oops to confirm").fill("oops")
    app.confirm("Delete")

    app.heading("Flags")
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    app.made("delete_flag", {"flag": "oops", "forced": False, "devices": 0})


def test_a_flag_devices_declare_is_deleted_only_by_saying_so(app, seeded):
    app.open_flag("new-ui")
    dialog = app.dialog()
    app.button("Delete").click()
    app.confirms(
        "Turns it off on 1 device at its next check-in.",
        "2 devices still declare it.",
        "Devices have declared it, so the name can never be used again.",
    )
    dialog.get_by_label("Type new-ui to confirm").fill("new-ui")
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()

    # Closing it is offered in its place.
    dialog.get_by_role("button", name="Close it instead").click()
    expect(dialog.get_by_label("Keep the behaviour")).to_be_visible()
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Delete").click()
    dialog.get_by_label("Type new-ui to confirm").fill("new-ui")
    dialog.get_by_label("Delete it although devices still declare it").check()
    app.check("delete-declared")
    app.confirm("Delete")
    app.heading("Flags")
    expect(app.names()).to_have_text(["fast-boot"])
    app.made("delete_flag", {"flag": "new-ui", "forced": True, "devices": 2})

    app.button("Create").click()
    dialog.get_by_label("Name").fill("new-ui")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags", 409)
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("never used again in this project")
    app.check("name-taken")


def test_a_decision_hooks_refusal_is_shown_in_the_confirmation(app, seeded):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    hook = {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"}
    app.server.api("POST", "/v1/decision-hooks", hook)
    app.open_flag("new-ui")

    app.rule("All devices").get_by_role("button", name="Turn on").click()
    app.confirms("Turns it on for 1 device and off for none at its next check-in.")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/settings/all", 403)
    app.dialog().get_by_role("button", name="Turn on").click()

    alert = app.dialog().get_by_role("alert")
    expect(alert).to_contain_text("the decision hook 1 (https://127.0.0.1:1) gave no decision")
    expect(alert).to_contain_text("its rule for that is to deny")
    app.check("denied")
    assert app.server.api("GET", "/v1/flags/new-ui")["settings"]["all_devices"] is None


def test_a_confirmation_outside_the_default_project_names_the_project(app, server):
    server.api("POST", "/v1/projects", {"name": "meters"})
    server.api("POST", "/v1/flags", {"name": "meter-only"}, project="meters")
    app.sign_in()
    ada = server.api("GET", "/v1/people")["people"][0]["id"]
    server.api("PUT", f"/v1/people/{ada}/install-admin", {"install_admin": True})
    app.open("flags/meter-only?project=meters")
    app.heading("meter-only")

    app.button("Disable").click()
    app.confirms("In the project meters", "No device changes at its next check-in.")
    app.confirm("Disable")

    expect(app.rule("Disabled")).to_contain_text("Disabled by Ada Admin")
    assert server.api("GET", "/v1/flags/meter-only", project="meters")["disabled"]["by"] == "Ada Admin"


# Who is offered what.


def changes(app):
    """Every control of the page that asks for a change."""
    main = app.page.get_by_role("main")
    return main.get_by_role("button").or_(main.get_by_role("switch", disabled=False))


def test_a_viewer_is_offered_no_change(app, seeded):
    app.server.api("PUT", "/v1/flags/new-ui/settings/devices/sensor-2", {"value": "on"})
    app.open_flag("new-ui", VIEWER)

    expect(app.region("Owners")).to_contain_text("seed")
    expect(app.rule("Individual devices")).to_contain_text("sensor-2")
    expect(changes(app)).to_have_count(0)
    app.check("viewer")


def test_details_show_the_flags_values_alone_to_a_person_limited_to_groups(app, seeded):
    app.server.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    # The server tells the project's fields to nobody limited to groups, so the page does not ask.
    app.open("flags/new-ui")
    app.heading("new-ui")
    expect(app.region("Details")).to_contain_text("No details are set.")
    app.check("details-limited")


def test_a_person_limited_to_a_group_changes_the_flag_for_it_alone(app, seeded):
    app.server.api("POST", "/v1/groups", {"name": "field"})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.settle()
    app.open("flags/fast-boot")
    app.heading("fast-boot")

    for barred in ["Close", "Disable", "Edit limits", "Add owner", "Edit details", "Delete", "Turn on"]:
        expect(app.button(barred)).to_have_count(0)
    app.button("Add group").click()
    # The server suggests only the groups they reach.
    app.dialog().get_by_label("Group", exact=True).click()
    expect(app.dialog().get_by_role("option")).to_have_text(["lab"])
    app.dialog().get_by_label("Group", exact=True).fill("lab")
    app.confirms("No device changes at its next check-in.")
    app.check("limited-add-group")
    app.confirm("Add group")
    assert app.logged("set_setting")[0] == "Vic Viewer"
    expect(app.rule("Device groups").get_by_role("link", name="lab")).to_be_visible()


def test_a_person_limited_to_their_own_flags_changes_those_alone(app, seeded):
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": None, "own_flags": True})
    app.settle()
    app.open("flags/new-ui")
    app.heading("new-ui")
    expect(changes(app)).to_have_count(0)
    app.settle()

    vic = next(each["id"] for each in app.server.api("GET", "/v1/people")["people"])
    app.server.api("PUT", f"/v1/flags/new-ui/owners/person/{vic}")
    app.page.reload()

    for offered in ["Close", "Disable", "Edit limits", "Add group", "Add owner", "Edit details", "Delete"]:
        expect(app.button(offered)).to_be_visible()
    app.settle()
    # They may not list people, so they name one by ID.
    app.button("Add owner").click()
    app.dialog().get_by_label("Person", exact=True).check()
    app.dialog().get_by_label("ID of the person").fill("99")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/owners/person/99", 404)
    app.dialog().get_by_role("button", name="Add").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("99")
    app.check("owner-by-id")


def test_closing_and_deleting_are_offered_by_the_permission_for_each(app, seeded):
    roles = {"closer": ["devices.read", "flags.close"], "deleter": ["flags.delete"], "setter": ["flags.set-all"]}
    for name, permissions in roles.items():
        app.server.api("POST", "/v1/roles", {"name": name, "permissions": permissions})
    app.sign_in(VIEWER)
    dialog = app.dialog()

    def as_role(role):
        app.limit(VIEWER, {"role": role, "groups": None, "own_flags": False})
        app.open("flags/new-ui")
        app.heading("new-ui")
        app.settle()

    as_role("setter")
    for barred in ["Close", "Delete"]:
        expect(app.button(barred)).to_have_count(0)
    as_role("deleter")
    expect(app.button("Close")).to_have_count(0)
    app.button("Delete").click()
    app.confirms("Delete only a flag made by mistake.", "Devices have declared it")
    expect(dialog.get_by_role("button", name="Close it instead")).to_have_count(0)
    # They can't see that devices declare it, so the server says so.
    dialog.get_by_label("Type new-ui to confirm").fill("new-ui")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui?force=false", 409)
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("devices still report declaring the flag")
    expect(dialog.get_by_role("alert")).not_to_contain_text("1.4.0")
    app.check("delete-unseen")
    dialog.get_by_role("button", name="Cancel").click()

    # Closing as dropped turns it on nowhere. Keeping it and reopening it can.
    as_role("closer")
    expect(app.button("Delete")).to_have_count(0)
    app.button("Close").click()
    expect(dialog.get_by_label("Keep the behaviour")).to_be_disabled()
    dialog.get_by_label("Drop the behaviour").check()
    app.confirms("1 device turned off")
    app.check("close-limited")
    app.confirm("Close as dropped")
    expect(app.region("Closed: dropped")).to_be_visible()
    assert app.logged("set_state") == ("Vic Viewer", moved("dropped", "active"))
    expect(app.button("Reopen")).to_have_count(0)


def test_a_person_who_cannot_see_devices_is_told_whom_a_change_reaches(app, seeded):
    app.server.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set", "flags.set-all", "flags.disable"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    app.settle()
    app.open("flags/new-ui")
    app.heading("new-ui")
    expect(app.region("Device health")).to_have_count(0)

    app.button("Disable").click()
    app.confirms("Reaches every device at its next check-in.")
    app.check("reach-without-counts")
    app.dialog().get_by_role("button", name="Cancel").click()
    app.rule("Device groups").get_by_role("switch").click()
    app.confirms("Reaches every device in the group at its next check-in.")


def test_a_person_who_cannot_see_devices_retries_by_id_and_on_all(app, seeded):
    app.server.check_in("sensor-3", ["fast-boot"], {"fast-boot": REVERTED})
    app.server.api("POST", "/v1/roles", {"name": "retrier", "permissions": ["flags.retry"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "retrier", "groups": None, "own_flags": False})
    app.settle()
    app.open("flags/fast-boot")
    app.heading("fast-boot")
    rule, dialog = app.rule("Devices that reverted it stay off"), app.dialog()
    expect(rule).to_contain_text("You can't see devices")
    expect(rule).not_to_contain_text("Not in use")

    app.button("Retry a device").click()
    expect(dialog.get_by_role("button", name="Retry")).to_be_disabled()
    dialog.get_by_label("Device ID").fill("sensor-3")
    app.confirms("Reaches the device at its next check-in, if it reverted the flag.")
    app.check("retry-by-id")
    dialog.get_by_role("button", name="Retry").click()
    expect(dialog.get_by_role("status")).to_have_text("Retried on 1 device.")
    app.confirm("Close")
    assert app.logged("retry") == ("Vic Viewer", {"flag": "fast-boot", "device": "sensor-3", "retried": 1})

    app.button("Retry all").click()
    app.confirms("Reaches every device that reverted it at its next check-in.")
    dialog.get_by_role("button", name="Retry").click()
    expect(dialog.get_by_role("status")).to_have_text("Retried on 2 devices.")
    app.confirm("Close")
    assert app.logged("retry") == ("Vic Viewer", {"flag": "fast-boot", "device": None, "retried": 2})


def test_adding_a_group_searches_the_server_and_never_reads_every_group(app, server):
    for number in range(30):
        server.api("POST", "/v1/groups", {"name": f"site-{number:02}"})
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    app.open_flag("new-ui")

    app.button("Add group").click()
    options = app.dialog().get_by_role("option")
    app.dialog().get_by_label("Group", exact=True).click()
    expect(options).to_have_count(20)
    # site-2 names no group, so its preview is refused.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/preview", 404)
    app.dialog().get_by_label("Group", exact=True).press_sequentially("site-2")
    expect(options).to_have_count(10)
    options.filter(has_text="site-29").click()
    expect(app.dialog().get_by_label("Group", exact=True)).to_have_value("site-29")
    expect(app.dialog()).to_contain_text("No device changes at its next check-in.")
    app.confirm("Add group")

    groups = [urllib.parse.parse_qs(url.query) for url in map(urllib.parse.urlsplit, asked) if url.path == "/api/v1/groups"]
    assert {each["limit"][0] for each in groups} == {"20"}
    # Typing asks once it rests, not at every key.
    assert len(groups) < 7, groups


def test_groups_that_cannot_be_read_are_not_shown_as_none(app, seeded):
    app.open_flag("new-ui")
    url = f"{app.server.url}/api/v1/groups?limit=20"
    app.watch.expect_refusal(url, 500)
    app.page.route(url, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))

    app.button("Add group").click()

    expect(app.dialog().get_by_role("alert")).to_have_text("the database is gone")


# Keeping the page current.


@pytest.fixture
def quick(tmp_path, page, shot, watch, axe, context):
    """A server whose pages read again each second."""
    (tmp_path / "quick").mkdir()
    server = Server(tmp_path / "quick", refresh_seconds=1)
    watch.__init__(context, hosts=[server.url, server.provider.issuer])
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    server.check_in("sensor-1", ["new-ui"], {})
    yield FlagPage(page, server, shot, watch, axe)
    server.close()


def test_a_rollout_just_raised_is_not_rolled_out_by_the_counts_before_it(quick):
    app = quick
    app.server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "off"})
    app.server.api("PUT", "/v1/flags/new-ui/settings/devices/sensor-1", {"value": "on"})
    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": CONFIRMED})
    app.server.check_in("sensor-2", ["new-ui"], {})
    app.open_flag("new-ui")
    health = app.region("Device health")
    expect(health).to_contain_text("Confirmed1")
    expect(health).to_contain_text("Not yet reported0")
    main = app.page.get_by_role("main")
    held = []
    app.page.route("**/api/v1/flags/new-ui/status", lambda route: held.append(route))

    app.server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    expect(app.rule("All devices")).to_contain_text("100%")
    # The page has the flag as it is now, and counts from before.
    expect(health).to_contain_text("Not yet reported0")
    expect(main).not_to_contain_text("Rolled out")

    while not held:
        app.page.wait_for_timeout(20)
    for route in held:
        route.continue_()
    app.page.unroute_all()
    expect(health).to_contain_text("Not yet reported1")
    expect(main).not_to_contain_text("Rolled out")
    app.server.check_in("sensor-2", ["new-ui"], {"new-ui": CONFIRMED})
    expect(main).to_contain_text("Rolled out")


def test_a_devices_report_changes_an_open_page(quick):
    app = quick
    app.open_flag("new-ui")
    health = app.region("Device health")
    expect(health).to_contain_text("Not yet reported1")
    # Whatever happens below, the person goes on typing.
    app.button("Add device").click()
    typed = app.dialog().get_by_label("Device ID")
    typed.fill("sensor-9")

    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": ON_TRIAL})
    expect(health).to_contain_text("On trial1")
    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": CONFIRMED})
    expect(health).to_contain_text("Confirmed1")
    expect(app.page.get_by_role("main")).to_contain_text("Rolled out")
    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": REVERTED})
    expect(health).to_contain_text("Why devices reverted it: Reset 1")
    expect(app.rule("Devices that reverted it stay off")).to_contain_text("sensor-1")
    # Another person's change shows too.
    app.server.api("PUT", "/v1/flags/new-ui/disable")
    expect(app.rule("Disabled")).to_contain_text("Disabled by seed")

    expect(typed).to_have_value("sensor-9")
    expect(typed).to_be_focused()


def test_devices_that_still_report_a_disabled_flag_on_are_said(quick):
    app = quick
    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": CONFIRMED})
    app.open_flag("new-ui")
    health = app.region("Device health")
    expect(health).to_contain_text("The rules turn it on for 1 device.")
    expect(health).to_contain_text("1 device last reported it on.")
    note = "1 device the rules now turn off still runs it, until the next check-in."
    expect(health).not_to_contain_text(note)

    app.server.api("PUT", "/v1/flags/new-ui/disable")
    expect(health).to_contain_text("The rules turn it on for 0 devices.")
    expect(health).to_contain_text("1 device last reported it on.")
    expect(health).to_contain_text(note)
    app.check("disabled-still-on")

    app.server.check_in("sensor-1", ["new-ui"], {"new-ui": OFF})
    expect(health).to_contain_text("0 devices last reported it on.")
    expect(health).not_to_contain_text(note)


def test_what_is_slow_to_count_is_read_once(quick):
    app = quick
    app.server.api("POST", "/v1/groups", {"name": "lab"})
    app.server.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "on"})
    app.server.api("PUT", "/v1/flags/new-ui/state", {"state": "kept"})
    asked = []

    def count(path, query=""):
        return len([url for url in asked if urllib.parse.urlsplit(url).path == path and query in url])

    app.sign_in(path="flags/new-ui", heading="new-ui")
    expect(app.region("Closed: kept")).to_contain_text("1 device still declares it")
    expect(app.rule("Device groups")).to_contain_text("0 devices in the group")
    app.page.on("request", lambda request: asked.append(request.url))
    while count("/api/v1/flags/new-ui/status") < 3:
        app.page.wait_for_timeout(50)
    assert count("/api/v1/stale-flags") == 0
    assert count("/api/v1/groups") == 0

    # Every number of a dialog is of the moment it opened.
    app.server.api("PUT", "/v1/flags/new-ui/state", {"state": "active"})
    app.button("Close").click()
    app.dialog().get_by_label("Drop the behaviour").check()
    app.confirms("1 device turned off", "1 device still declares it")
    app.server.check_in("sensor-2", ["new-ui"], {})
    expect(app.region("Device health")).to_contain_text("The rules turn it on for 2 devices.")
    app.confirms("1 device turned off", "1 device still declares it")


def test_a_page_stays_as_it_is_while_the_server_cannot_be_reached(quick):
    app = quick
    app.open_flag("new-ui")
    app.button("Add device").click()
    app.dialog().get_by_label("Device ID").fill("sensor-9")
    # sensor-9 has not checked in, so no device IoF knows changes.
    expect(app.dialog()).to_contain_text("No device changes at its next check-in.")
    session = f"{app.server.url}/api/session"
    app.watch.expect_refusal(session, 500)
    failed = []

    def fail(route):
        failed.append(route)
        route.fulfill(status=500, json={"error": "the database is gone"})

    app.page.route(session, fail)
    while len(failed) < 2:
        app.page.wait_for_timeout(50)

    expect(app.dialog().get_by_label("Device ID")).to_have_value("sensor-9")


@pytest.mark.parametrize(
    "path, heading, read",
    [
        ("flags", "Flags", "/api/v1/flags"),
        ("flags/new-ui", "new-ui", "/api/v1/flags/new-ui/status"),
        ("devices", "Devices", "/api/v1/devices"),
        ("devices/sensor-1", "sensor-1", "/api/v1/devices/sensor-1"),
        ("groups", "Groups", "/api/v1/groups"),
        ("groups/lab", "lab", "/api/v1/groups"),
    ],
)
def test_a_visible_page_reads_again_every_10_seconds_and_when_it_is_shown(app, seeded, path, heading, read):
    app.page.add_init_script(
        """Object.defineProperty(document, "visibilityState", { get: () => window.away ? "hidden" : "visible" });
        window.show = shown => { window.away = !shown; document.dispatchEvent(new Event("visibilitychange", { bubbles: true })); };"""
    )
    app.page.clock.install()
    app.sign_in(path=path, heading=heading)
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    def reads():
        """How often the page asked for what it shows. The list of flags asks for its counts
        apart, as often."""
        app.settle()
        urls = [url for url in asked if urllib.parse.urlsplit(url).path == read]
        asked.clear()
        times = {urls.count(url) for url in urls} or {0}
        assert len(times) == 1, urls
        return times.pop()

    app.page.clock.run_for(5_000)
    assert reads() == 0
    app.page.clock.run_for(6_000)
    assert reads() == 1

    app.page.evaluate("show(false)")
    app.page.clock.run_for(60_000)
    assert reads() == 0
    app.page.evaluate("show(true)")
    assert reads() == 1


@pytest.mark.changes("PUT /v1/flags/{name}/fields")
def test_a_flag_field_with_choices_is_set_from_a_list_of_them(app, seeded):
    app.server.api("POST", "/v1/fields", {"on": "flag", "name": "state", "choices": ["open", "done"]})
    app.open_flag("new-ui")
    details, dialog = app.region("Details"), app.dialog()
    expect(details).to_contain_text("No value")
    details.get_by_role("button", name="Edit details").click()
    state = dialog.get_by_label("state")
    expect(state.locator("option")).to_have_text(["No value", "open", "done"])
    state.select_option("done")
    app.check("fields-choices")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"state": "done"}})
    expect(details).to_contain_text("done")


def reach(app):
    """The bar that says how far the flag reaches and offers the next step."""
    return app.region("Reach")


def stage(app):
    """The stage of the bar the flag is at."""
    return reach(app).locator("li[aria-current=step]")


@pytest.mark.changes("PUT /v1/flags/{name}/settings/groups/{group}")
def test_the_reach_bar_offers_a_group_first_to_a_flag_on_for_no_device(app, seeded):
    app.open_flag("fast-boot")
    expect(reach(app).get_by_role("heading", level=2)).to_have_text("On for no device yet")
    expect(stage(app)).to_contain_text("No devices")
    expect(reach(app)).to_contain_text("Next step")
    # The rollout schedules plugin is off, so no schedule is offered.
    expect(reach(app).get_by_role("button", name="Create a schedule")).to_have_count(0)
    app.check("reach-none")

    reach(app).get_by_role("button", name="Turn on for a group", exact=True).click()
    expect(app.page.get_by_role("dialog", name="Add a group to fast-boot")).to_be_visible()
    app.dialog().get_by_label("Group").fill("lab")
    app.confirm("Add group")
    app.made("set_setting", {"flag": "fast-boot", "scope": "group", "group": "lab", "value": "on"})
    expect(reach(app).get_by_role("heading", level=2)).to_have_text("On for 1 group")
    expect(stage(app)).to_contain_text("Some groups")


@pytest.mark.changes("PUT /v1/flags/{name}/settings/all", "PUT /v1/flags/{name}/state", "PUT /v1/flags/{name}/disable")
def test_the_reach_bar_walks_a_flag_from_a_group_to_closed_as_kept(app, seeded):
    app.open_flag("new-ui")
    bar = reach(app)
    expect(bar.get_by_role("heading", level=2)).to_have_text("On for 1 group")
    expect(stage(app)).to_contain_text("1 device on")
    # With no schedules, a group then a share of every device come next.
    expect(bar.get_by_role("button")).to_have_text(["Turn on for a group", "Turn on for a percentage"])
    app.check("reach-groups")

    bar.get_by_role("button", name="Turn on for a percentage").click()
    expect(app.page.get_by_role("dialog", name="Roll out new-ui")).to_be_visible()
    app.dialog().get_by_label("Share of all devices, in percent").fill("25")
    app.confirm("Set to 25%")
    app.made("set_setting", {"flag": "new-ui", "scope": "all", "value": "25%"})
    expect(bar.get_by_role("heading", level=2)).to_have_text("On for 25% of devices, and 1 group")
    expect(stage(app)).to_contain_text("A percentage")
    expect(bar.get_by_role("button", name="Turn on for a percentage")).to_contain_text("now 25%")
    app.check("reach-percent")

    bar.get_by_role("button", name="Turn on for every device").click()
    expect(app.page.get_by_role("dialog", name="Turn new-ui on for all devices")).to_be_visible()
    app.confirm("Turn on")
    app.made("set_setting", {"flag": "new-ui", "scope": "all", "value": "on"})
    expect(bar.get_by_role("heading", level=2)).to_have_text("On for every device")
    # sensor-1 has it on trial still, so it is not yet time to close it.
    expect(bar).to_contain_text("Once each has confirmed it, close it.")
    expect(bar.get_by_role("button", name="Close as kept")).to_have_count(0)

    app.server.check_in("sensor-1", ["new-ui", "fast-boot"], {"new-ui": CONFIRMED, "fast-boot": REVERTED})
    app.page.reload()
    app.settle()
    expect(app.page.get_by_role("main").locator("header")).to_contain_text("Rolled out")
    expect(bar).to_contain_text("It works everywhere it can.")
    expect(bar.get_by_role("button")).to_have_text(["Close as kept", "Close as dropped"])
    app.check("reach-every")

    bar.get_by_role("button", name="Close as kept").click()
    expect(app.page.get_by_role("dialog", name="Close new-ui")).to_be_visible()
    expect(app.dialog().get_by_label("Keep the behaviour")).to_be_checked()
    app.confirm("Close as kept")
    app.made("set_state", {"flag": "new-ui", "from": "active", "state": "kept"})

    expect(bar.get_by_role("heading", level=2)).to_contain_text("Closed as kept, just now")
    expect(stage(app)).to_contain_text("Closed")
    expect(bar).to_contain_text("2 devices still run firmware with its check.")
    expect(bar).not_to_contain_text("Next step")
    expect(bar.get_by_role("button")).to_have_text(["Reopen", "Disable"])
    # The bar comes before the closed flag's banner.
    expect(app.page.get_by_role("main").get_by_role("region").first).to_have_accessible_name("Reach")
    expect(app.region("Closed: kept")).to_be_visible()
    app.check("reach-kept")

    bar.get_by_role("button", name="Reopen new-ui").click()
    expect(app.page.get_by_role("dialog", name="Reopen new-ui")).to_be_visible()
    app.dialog().get_by_role("button", name="Cancel").click()
    # The header offers both too.
    expect(app.button("Reopen")).to_be_visible()
    expect(app.button("Disable")).to_be_visible()

    # Disabled, a flag closed as kept is off on every device, and the bar says so.
    bar.get_by_role("button", name="Disable new-ui").click()
    expect(app.page.get_by_role("dialog", name="Disable new-ui")).to_be_visible()
    app.confirm("Disable")
    app.made("disable_flag", {"flag": "new-ui"})
    expect(bar.get_by_role("heading", level=2)).to_contain_text("Closed as kept, disabled")
    expect(bar).to_contain_text("It is disabled, so it stays off until it is enabled.")
    expect(bar.get_by_role("button")).to_have_text(["Reopen", "Enable"])
    app.check("reach-kept-disabled")


@pytest.mark.changes("PUT /v1/flags/{name}/state")
def test_the_reach_bar_of_a_flag_closed_as_dropped_offers_only_reopening(app, seeded):
    app.open_flag("fast-boot")
    app.button("Close").click()
    app.dialog().get_by_label("Drop the behaviour").check()
    app.confirm("Close as dropped")

    bar = reach(app)
    expect(bar.get_by_role("heading", level=2)).to_contain_text("Closed as dropped")
    expect(stage(app)).to_contain_text("dropped")
    expect(bar).not_to_contain_text("Next step")
    # A flag closed as dropped takes no disabling.
    expect(bar.get_by_role("button")).to_have_text(["Reopen"])
    app.check("reach-dropped")


def test_the_reach_bar_says_a_flag_is_frozen_or_disabled_and_offers_to_undo_it(app, seeded):
    seeded.api("PUT", "/v1/flags/new-ui/freeze")
    app.open_flag("new-ui")
    bar = reach(app)
    expect(bar.get_by_role("heading", level=2)).to_have_text("Frozen at 1 group")
    # The marker stays where the settings reach.
    expect(stage(app)).to_contain_text("Some groups")
    expect(bar).to_contain_text("Frozen by")
    expect(bar).to_contain_text("On for the devices that had it, and given to no other, whatever the settings say.")
    expect(bar.get_by_role("button", name=re.compile("^Turn on"))).to_have_count(0)
    app.check("reach-frozen")
    bar.get_by_role("button", name="Unfreeze new-ui").click()
    expect(app.page.get_by_role("dialog", name="Unfreeze new-ui")).to_be_visible()
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(app.button("Unfreeze")).to_be_visible()

    seeded.api("DELETE", "/v1/flags/new-ui/freeze")
    seeded.api("PUT", "/v1/flags/new-ui/disable")
    app.page.reload()
    expect(bar.get_by_role("heading", level=2)).to_have_text("Disabled: off on every device")
    expect(stage(app)).to_contain_text("Some groups")
    expect(bar).to_contain_text("Disabled by")
    expect(bar).to_contain_text("Off on every device, whatever its settings say.")
    expect(bar.get_by_role("button")).to_have_text(["Enable", "Close as dropped"])
    app.check("reach-disabled")
    bar.get_by_role("button", name="Enable new-ui").click()
    expect(app.page.get_by_role("dialog", name="Enable new-ui")).to_be_visible()
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(app.button("Enable")).to_be_visible()


def test_a_viewer_sees_the_reach_bar_with_no_step(app, seeded):
    app.open_flag("new-ui", person=VIEWER)
    bar = reach(app)
    expect(bar.get_by_role("heading", level=2)).to_have_text("On for 1 group")
    expect(bar.get_by_role("button")).to_have_count(0)
