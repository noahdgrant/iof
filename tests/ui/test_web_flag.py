"""A flag's page of the web application (design/ui.md, "A flag's page", "Changes and
confirmation" and "Keeping pages current"): each change, from what its confirmation says it
reaches to its change log entry, and the page following its devices."""
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, VIEWER
from server import CONFIRMED, ON_TRIAL, REVERTED, Server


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

    def made(self, action, detail, says=None):
        """The change is the latest of its `action` in the log, as the person's, and the
        page's history has it first, in the words `says`."""
        by, logged = self.logged(action)
        assert (by, {key: logged[key] for key in detail}) == ("Ada Admin", detail)
        if says:
            history = self.page.get_by_role("main").locator("ol").last.get_by_role("listitem")
            expect(history.first).to_contain_text(f"Ada Admin {says}")


@pytest.fixture
def app(page, server, shot, watch, axe):
    return FlagPage(page, server, shot, watch, axe)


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
            "Closed as dropped",
            "Disabled",
            "Unsupported devices",
            "Devices that reverted it stay off",
            "Closed as kept",
            "Individual devices",
            "Device groups",
            "All devices",
            "Otherwise off",
        ]
    )
    for unused in ["Closed as dropped", "Disabled", "Unsupported devices", "Closed as kept", "Individual devices", "All devices"]:
        expect(app.rule(unused)).to_contain_text("Not in use")
    expect(app.rule("Device groups")).not_to_contain_text("Not in use")
    expect(app.rule("Device groups")).to_contain_text("1 device checked in")


def test_a_flag_is_disabled_and_enabled(app, seeded):
    app.open_flag("new-ui")

    app.button("Disable").click()
    app.confirms("Off on every device, whatever its settings say.", "Reaches 2 devices at their next check-in.", off=True)
    app.check("disable")
    app.dialog().get_by_role("button", name="Cancel").click()
    assert app.server.api("GET", "/v1/flags/new-ui")["killed"] is None
    app.button("Disable").click()
    app.confirm("Disable")
    app.made("kill", {"flag": "new-ui"}, says="disabled the flag")
    expect(app.rule("Disabled")).to_contain_text("Disabled by Ada Admin, just now.")
    app.check("disabled")

    app.button("Enable").click()
    app.confirms("clears every setting of the flag", "Reaches 2 devices", off=True)
    app.confirm("Enable")
    app.made("lift_kill", {"flag": "new-ui"}, says="enabled the flag, which cleared its settings")
    expect(app.rule("Device groups")).to_contain_text("Not in use")


def test_a_flag_is_set_for_all_devices(app, seeded):
    app.open_flag("new-ui")
    rule = app.rule("All devices")

    def button(name):
        return rule.get_by_role("button", name=name, exact=True)

    button("Turn on").click()
    app.confirms("The setting for all devices becomes on.", "Reaches 2 devices at their next check-in.")
    app.confirm("Turn on")
    app.made("set_setting", {"scope": "all", "value": "on"}, says="turned it on for all devices")

    button("Turn off").click()
    app.confirms("The setting for all devices becomes off.", "Reaches 2 devices", off=True)
    app.confirm("Turn off")
    app.made("set_setting", {"scope": "all", "value": "off"}, says="turned it off for all devices")

    button("Change the share of all devices, now 0%").click()
    share = app.dialog().get_by_label("Share of all devices, in percent")
    share.fill("2.5")
    expect(app.dialog().get_by_role("button", name="Set", exact=True)).to_be_disabled()
    app.dialog().get_by_role("button", name="50%", exact=True).click()
    expect(share).to_have_value("50")
    expect(app.dialog()).to_contain_text(re.compile(r"Takes in [012] of 2 devices at their next check-in\."))
    app.check("rollout")
    app.confirm("Set to 50%")
    app.made("set_setting", {"scope": "all", "value": "50%"}, says="set it to 50% of all devices")
    expect(rule).to_contain_text(re.compile(r"\([012] of 2 picked\)"))

    button("Clear").click()
    app.confirms("so the rules below it decide", "Reaches 2 devices", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {"scope": "all", "value": "unset"}, says="cleared the setting for all devices")
    expect(rule).to_contain_text("No setting for all devices.")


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
    expect(dialog.locator("datalist option")).to_have_count(1)
    expect(dialog.locator("datalist option")).to_have_attribute("value", "field")
    group.fill("field")
    expect(dialog).to_contain_text("Reaches 2 devices at their next check-in.")
    dialog.get_by_label("A percentage").check()
    dialog.get_by_label("Share of the group, in percent").fill("25")
    expect(dialog).to_contain_text(re.compile(r"Takes in [012] of 2 devices"))
    app.check("add-group")
    app.confirm("Add group")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "25%"}, says="set it to 25% of group field")
    expect(rule).to_contain_text(re.compile(r"[012] of 2 devices in"))

    app.button("Add group").click()
    group.fill("field")
    expect(dialog.get_by_role("alert")).to_have_text("The group field has a setting already.")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Percentage for group field").click()
    dialog.get_by_label("Share of group field, in percent").fill("10")
    app.confirms("On for 25% of group field now.")
    app.confirm("Set to 10%")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "10%"})

    switch = rule.get_by_role("switch", name="group field on", exact=True)
    switch.click()
    app.confirms("Off wins over another group's on.", "Reaches 2 devices", off=True)
    app.confirm("Turn off")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "off"}, says="turned it off for group field")
    switch.click()
    app.confirms("Reaches 2 devices")
    app.confirm("Turn on")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "on"}, says="turned it on for group field")

    app.button("Clear the setting of group field").click()
    app.confirms("Reaches 2 devices", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {"scope": "group", "group": "field", "value": "unset"}, says="cleared the setting for group field")
    expect(rule).to_contain_text("Not in use")


def test_a_flag_is_set_for_a_device(app, seeded):
    app.open_flag("new-ui")
    rule, dialog = app.rule("Individual devices"), app.dialog()

    app.button("Add device").click()
    dialog.get_by_label("Device ID").fill("sensor-2")
    expect(dialog.locator("datalist option")).to_have_count(1)
    dialog.get_by_label("off", exact=True).check()
    app.confirms("Reaches 1 device at its next check-in.")
    app.check("add-device")
    app.confirm("Add device")
    device = {"scope": "device", "device": "sensor-2"}
    app.made("set_setting", {**device, "value": "off"}, says="turned it off for device sensor-2")

    switch = rule.get_by_role("switch", name="device sensor-2 on", exact=True)
    switch.click()
    app.confirms("Reaches 1 device")
    app.confirm("Turn on")
    app.made("set_setting", {**device, "value": "on"}, says="turned it on for device sensor-2")
    app.button("Clear the setting of device sensor-2").click()
    app.confirms("Reaches 1 device", off=True)
    app.confirm("Clear setting")
    app.made("set_setting", {**device, "value": "unset"}, says="cleared the setting for device sensor-2")


def test_a_flag_is_retried_on_one_device_and_on_all(app, seeded):
    for device in ["sensor-3", "sensor-4"]:
        app.server.check_in(device, ["fast-boot"], {"fast-boot": REVERTED})
    app.open_flag("fast-boot")
    health = app.region("Device health")
    expect(health).to_contain_text("Why devices reverted it: Reset 3")

    app.button("Retry on sensor-3").click()
    app.confirms("The device takes the flag on trial again.", "Reaches 1 device at its next check-in.")
    app.dialog().get_by_role("button", name="Retry").click()
    expect(app.dialog().get_by_role("status")).to_have_text("Retried on 1 device.")
    app.confirm("Close")
    app.made("retry", {"flag": "fast-boot", "device": "sensor-3"}, says="retried it on sensor-3")

    app.button("Retry all").click()
    app.confirms("Each device that reverted it takes the flag on trial again.", "Reaches 3 devices")
    app.dialog().get_by_role("button", name="Retry").click()
    expect(app.dialog().get_by_role("status")).to_contain_text("Retried on")
    app.confirm("Close")
    app.made("retry", {"flag": "fast-boot"})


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
    dialog.get_by_label("Hardware revisions").fill("rev-b\nrev-c")
    app.confirms("The flag is off on every device these leave out", "Reaches 2 devices at their next check-in.")
    app.check("limits")
    app.confirm("Save")
    limits = {"firmware": [{"exact": "1.3.0"}, {"min": "1.4.0"}], "hardware": ["rev-b", "rev-c"]}
    app.made("set_limits", {"flag": "new-ui", **limits}, says="changed the limits")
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
    dialog.get_by_label("Hardware revisions").fill("")
    app.confirms("With no limits, the flag works on every firmware version", "Reaches 2 devices")
    app.confirm("Save")
    app.made("set_limits", {"firmware": [], "hardware": []}, says="removed the limits")
    expect(rule).to_contain_text("Not in use")


def test_a_flags_fields_are_set(app, seeded):
    app.open_flag("new-ui")
    fields, dialog = app.region("Fields"), app.dialog()
    expect(fields).to_contain_text("No fields are set.")
    fields.get_by_role("button", name="Edit").click()
    app.confirms("The project has no fields for flags.")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_role("button", name="Cancel").click()

    for name in ["ticket", "area"]:
        app.server.api("POST", "/v1/fields", {"on": "flag", "name": name})
    app.settle()
    fields.get_by_role("button", name="Edit").click()
    dialog.get_by_label("ticket").fill("FW-212")
    dialog.get_by_label("area").fill("display")
    app.check("fields")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"ticket": "FW-212", "area": "display"}}, says="changed its fields")
    expect(fields).to_contain_text("FW-212")

    # It starts with what is there, so changing one keeps the other.
    fields.get_by_role("button", name="Edit").click()
    expect(dialog.get_by_label("area")).to_have_value("display")
    dialog.get_by_label("ticket").fill("")
    app.confirm("Save")
    app.made("set_flag_fields", {"fields": {"area": "display"}})
    expect(fields).not_to_contain_text("FW-212")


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
    app.made("add_owner", {"kind": "team", "id": team}, says="added the owner Displays")
    pick("Person", "ada", "Ada Admin")
    app.confirm("Add")
    app.made("add_owner", {"kind": "person"}, says="added the owner Ada Admin")
    pick("Key", "script", "ci-script")
    app.confirm("Add")
    app.made("add_owner", {"kind": "key"}, says="added the owner ci-script")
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


def test_a_flag_is_closed_as_kept_reopened_and_closed_as_dropped(app, seeded):
    app.open_flag("new-ui")
    dialog = app.dialog()

    app.button("Close").click()
    expect(dialog.get_by_role("button", name="Close", exact=True)).to_be_disabled()
    dialog.get_by_label("Keep the behaviour").check()
    app.confirms("1 more device turned on", "1 device still on trial", "2 devices still declare it")
    app.check("close-kept")
    app.confirm("Close as kept")
    app.made("set_state", {"flag": "new-ui"}, says="closed it as kept")
    expect(app.region("Closed: kept")).to_contain_text("Older firmware gets it on until the device updates.")
    expect(app.rule("Closed as kept")).to_contain_text("On for every other device")
    for unused in ["Closed as dropped", "Device groups", "Otherwise off"]:
        expect(app.rule(unused)).to_contain_text("Not in use")
    app.check("kept")

    app.button("Reopen").click()
    app.confirms("turned off", "The flag returns to: lab.", off=True)
    app.check("reopen")
    app.confirm("Reopen")
    app.made("set_state", {"flag": "new-ui"}, says="reopened it")

    app.button("Close").click()
    dialog.get_by_label("Drop the behaviour").check()
    app.confirms("turned off", "2 devices still declare it")
    app.check("close-dropped")
    app.confirm("Close as dropped")
    app.made("set_state", {"flag": "new-ui"}, says="closed it as dropped")
    expect(app.rule("Closed as dropped")).to_contain_text("Off for every device")
    for gone in ["Disable", "Edit limits", "Add group", "Add device", "Reopen"]:
        button = app.button(gone)
        expect(button).to_have_count(1 if gone == "Reopen" else 0)
    # Who owns it and what describes it can still change.
    expect(app.button("Add owner")).to_be_visible()
    app.check("dropped")


def test_a_flag_made_by_mistake_is_deleted(app, seeded):
    app.server.api("POST", "/v1/flags", {"name": "oops"})
    app.open_flag("oops")
    dialog = app.dialog()

    app.button("Delete").click()
    app.confirms("Delete only a flag made by mistake.", "No device declares it now.", off=True)
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()
    app.check("delete")
    dialog.get_by_label("Type oops to confirm").fill("oops")
    app.confirm("Delete")

    app.heading("Flags")
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])
    app.made("delete_flag", {"flag": "oops"})


def test_a_decision_hooks_refusal_is_shown_in_the_confirmation(app, seeded):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    hook = {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"}
    app.server.api("POST", "/v1/decision-hooks", hook)
    app.open_flag("new-ui")

    app.rule("All devices").get_by_role("button", name="Turn on").click()
    app.confirms("Reaches 2 devices")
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
    app.confirms("In the project meters", "Reaches no devices.")
    app.confirm("Disable")

    expect(app.rule("Disabled")).to_contain_text("Disabled by Ada Admin")
    assert server.api("GET", "/v1/flags/meter-only", project="meters")["killed"]["by"] == "Ada Admin"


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


def test_a_person_limited_to_a_group_changes_the_flag_for_it_alone(app, seeded):
    app.server.api("POST", "/v1/groups", {"name": "field"})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.settle()
    app.open("flags/fast-boot")
    app.heading("fast-boot")

    for barred in ["Close", "Disable", "Edit limits", "Add owner", "Edit", "Delete", "Turn on"]:
        expect(app.button(barred)).to_have_count(0)
    app.button("Add group").click()
    # The server suggests only the groups they reach.
    expect(app.dialog().locator("datalist option")).to_have_count(1)
    app.dialog().get_by_label("Group", exact=True).fill("lab")
    app.confirms("Reaches 1 device")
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

    for offered in ["Close", "Disable", "Edit limits", "Add group", "Add owner", "Edit", "Delete"]:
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


def test_a_person_who_cannot_see_devices_is_told_whom_a_change_reaches(app, seeded):
    app.server.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set", "flags.set-all", "flags.kill"]})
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


def test_adding_a_group_searches_the_server_and_never_reads_every_group(app, server):
    for number in range(30):
        server.api("POST", "/v1/groups", {"name": f"site-{number:02}"})
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    app.open_flag("new-ui")

    app.button("Add group").click()
    options = app.dialog().locator("datalist option")
    expect(options).to_have_count(20)
    app.dialog().get_by_label("Group", exact=True).press_sequentially("site-29")
    expect(options).to_have_count(1)
    expect(app.dialog()).to_contain_text("Reaches no devices.")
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


def test_a_devices_report_changes_an_open_page(quick):
    app = quick
    app.open_flag("new-ui")
    health = app.region("Device health")
    expect(health).to_contain_text("Waiting for check-in1")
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
    app.server.api("PUT", "/v1/flags/new-ui/kill")
    expect(app.rule("Disabled")).to_contain_text("Disabled by seed")

    expect(typed).to_have_value("sensor-9")
    expect(typed).to_be_focused()


def test_a_page_stays_as_it_is_while_the_server_cannot_be_reached(quick):
    app = quick
    app.open_flag("new-ui")
    app.button("Add device").click()
    app.dialog().get_by_label("Device ID").fill("sensor-9")
    expect(app.dialog()).to_contain_text("Reaches 1 device")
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
    app.page.on("request", lambda request: asked.append(urllib.parse.urlsplit(request.url).path))

    def reads():
        app.settle()
        count = asked.count(read)
        asked.clear()
        return count

    app.page.clock.run_for(5_000)
    assert reads() == 0
    app.page.clock.run_for(6_000)
    assert reads() == 1

    app.page.evaluate("show(false)")
    app.page.clock.run_for(60_000)
    assert reads() == 0
    app.page.evaluate("show(true)")
    assert reads() == 1
