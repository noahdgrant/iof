"""The command palette and the keyboard shortcuts of the web application (design/ui.md, "The
keyboard"). Once signed in, a test here that does not say otherwise uses no pointer (IOF-321),
which the page itself watches for."""
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, VIEWER
from server import CONFIRMED, REVERTED


class Keys(App):
    """What a person does with the keyboard alone."""

    pointed = "window.pointed ?? 0"

    def sign_in(self, *args, **options):
        self.page.add_init_script("addEventListener('pointerdown', () => { window.pointed = (window.pointed ?? 0) + 1 }, true)")
        super().sign_in(*args, **options)
        # The page signing in led to is a new document.
        assert self.page.evaluate(self.pointed) == 0

    def press(self, *keys):
        for key in keys:
            self.page.keyboard.press(key)

    def type(self, text):
        self.page.keyboard.type(text)

    def focused(self):
        return self.page.locator(":focus")

    def tab_to(self, control):
        """Presses Tab until `control` has the focus."""
        expect(control).to_be_visible()
        for _ in range(80):
            if control.evaluate("control => control === document.activeElement"):
                return
            self.press("Tab")
        raise AssertionError("Tab never reached the control")

    def retype(self, field, text):
        self.tab_to(field)
        self.press("Control+a")
        self.type(text)

    def palette(self):
        return self.page.get_by_role("dialog", name="Command palette")

    def find(self, text):
        """Opens the palette and types `text`."""
        self.press("Control+k")
        expect(self.palette().get_by_role("combobox")).to_be_focused()
        self.type(text)

    def choices(self, group=None):
        inside = self.palette() if group is None else self.palette().get_by_role("group", name=group, exact=True)
        return inside.get_by_role("option")

    def chosen(self):
        """The choice Enter makes, which screen readers are told of as the box's own."""
        return self.palette().locator("[role=option][aria-selected=true]")

    def choose(self, text, choice):
        """Types `text` in the palette and chooses `choice` there."""
        self.find(text)
        expect(self.choices().filter(has_text=choice).first).to_be_visible()
        for _ in range(40):
            if choice in self.chosen().inner_text().split("\n"):
                break
            self.press("ArrowDown")
        else:
            raise AssertionError(f"the arrows never reached {choice}")
        self.press("Enter")
        expect(self.palette()).to_have_count(0)

    def press_row(self):
        """Opens the first row of the list."""
        expect(self.names().first).to_be_visible()
        self.settle()
        self.press("j", "Enter")

    def ask(self, text, change):
        """Asks for `change` from the palette, which opens its confirmation."""
        self.choose(text, change)
        expect(self.dialog()).to_be_visible()

    def make(self, button, says=None):
        """Makes the change the open dialog holds."""
        if says:
            expect(self.dialog()).to_contain_text(says)
        control = self.dialog().get_by_role("button", name=button, exact=True)
        expect(control).to_be_enabled()
        self.tab_to(control)
        self.press("Enter")
        expect(self.dialog()).to_have_count(0)

    def made(self, action, detail):
        """The latest of its `action` in the change log is the person's, with this `detail`."""
        by, logged = self.logged(action)
        assert (by, {key: logged.get(key) for key in detail}) == ("Ada Admin", detail)
        assert self.page.evaluate(self.pointed) == 0, "a pointer was used"

    def open_flag(self, name):
        self.sign_in(path=f"flags/{name}", heading=name)


@pytest.fixture
def app(page, server, shot, watch, axe):
    return Keys(page, server, shot, watch, axe)


# Each change to a flag.


def test_a_flag_is_created_and_switched_from_the_list(app, seeded):
    app.sign_in()
    app.ask("create", "Create flag")
    expect(app.dialog().get_by_label("Name")).to_be_focused()
    app.type("dark-mode")
    app.make("Create")
    app.made("create_flag", {"name": "dark-mode"})
    expect(app.row("dark-mode")).to_be_visible()

    app.ask("on dark", "Turn on dark-mode")
    app.make("Turn on", says="On for all devices.")
    app.made("set_setting", {"flag": "dark-mode", "scope": "all", "value": "on"})
    # The focus goes back to the control that makes the change.
    expect(app.page.get_by_role("switch", name="dark-mode on")).to_be_focused()

    app.ask("freeze new", "Freeze new-ui")
    app.make("Freeze", says="1 device keeps it")
    app.made("freeze_flag", {"flag": "new-ui", "devices": 1})
    expect(app.button("Unfreeze new-ui")).to_be_focused()
    app.ask("unfreeze", "Unfreeze new-ui")
    app.make("Unfreeze", says="No device changes at its next check-in.")
    app.made("unfreeze_flag", {"flag": "new-ui"})

    app.ask("disable new", "Disable new-ui")
    expect(app.dialog().get_by_role("button", name="Cancel")).to_be_focused()
    app.make("Disable", says="Turns it off for 1 device and on for none at its next check-in.")
    app.made("disable_flag", {"flag": "new-ui"})
    app.ask("enable", "Enable new-ui")
    app.make("Enable")
    app.made("enable_flag", {"flag": "new-ui"})

    app.ask("rollout fast", "Edit rollout of fast-boot")
    app.retype(app.dialog().get_by_label("Share of all devices, in percent"), "25")
    app.make("Set to 25%", says="IoF knows now. About 25% of devices that check in later get it.")
    app.made("set_setting", {"flag": "fast-boot", "scope": "all", "value": "25%"})


def test_a_flag_is_set_for_all_devices(app, seeded):
    app.open_flag("new-ui")
    every = {"flag": "new-ui", "scope": "all"}

    app.ask("turn on", "Turn on for all devices")
    app.make("Turn on", says="Turns it on for 1 device and off for none at its next check-in.")
    app.made("set_setting", {**every, "value": "on"})
    app.ask("turn off", "Turn off for all devices")
    app.make("Turn off")
    app.made("set_setting", {**every, "value": "off"})
    app.ask("share", "Edit the share of all devices")
    app.retype(app.dialog().get_by_label("Share of all devices, in percent"), "60")
    # Lab decides for sensor-1, so 60% picks among sensor-2 alone, whose place is above it.
    app.make("Set to 60%", says="Picks 0 of the 1 remaining device IoF knows now.")
    app.made("set_setting", {**every, "value": "60%"})
    app.ask("clear all", "Clear the setting for all devices")
    app.make("Clear setting")
    app.made("set_setting", {**every, "value": "unset"})

    app.ask("disable", "Disable")
    app.make("Disable")
    app.made("disable_flag", {"flag": "new-ui"})
    app.ask("enable", "Enable")
    app.make("Enable")
    app.made("enable_flag", {"flag": "new-ui"})


def test_a_flag_is_set_for_a_group_and_for_a_device(app, seeded):
    app.open_flag("fast-boot")

    app.ask("add group", "Add group")
    app.type("lab")
    app.make("Add group", says="No device changes at its next check-in.")
    group = {"flag": "fast-boot", "scope": "group", "group": "lab"}
    app.made("set_setting", {**group, "value": "on"})
    app.ask("percentage", "Percentage for group lab")
    app.retype(app.dialog().get_by_label("Share of group lab, in percent"), "50")
    app.make("Set to 50%")
    app.made("set_setting", {**group, "value": "50%"})
    app.ask("off lab", "Turn off for group lab")
    app.make("Turn off", says="No device changes at its next check-in.")
    app.made("set_setting", {**group, "value": "off"})
    app.ask("on for lab", "Turn on for group lab")
    app.make("Turn on")
    app.made("set_setting", {**group, "value": "on"})
    app.ask("clear lab", "Clear the setting of group lab")
    app.make("Clear setting")
    app.made("set_setting", {**group, "value": "unset"})

    app.ask("add device", "Add device")
    app.type("sensor-2")
    app.tab_to(app.dialog().get_by_role("radio", name="on", exact=True))
    app.press("ArrowRight")
    app.make("Add device", says="No device changes at its next check-in.")
    device = {"flag": "fast-boot", "scope": "device", "device": "sensor-2"}
    app.made("set_setting", {**device, "value": "off"})
    app.ask("on sensor", "Turn on for device sensor-2")
    app.make("Turn on")
    app.made("set_setting", {**device, "value": "on"})
    app.ask("clear sensor", "Clear the setting of device sensor-2")
    app.make("Clear setting")
    app.made("set_setting", {**device, "value": "unset"})


def test_a_flag_is_retried(app, seeded):
    app.server.check_in("sensor-3", ["fast-boot"], {"fast-boot": REVERTED})
    app.open_flag("fast-boot")
    expect(app.button("Retry on sensor-3")).to_be_visible()

    def retried(says):
        app.tab_to(app.dialog().get_by_role("button", name="Retry", exact=True))
        app.press("Enter")
        expect(app.dialog().get_by_role("status")).to_have_text(says)
        expect(app.dialog().get_by_role("button", name="Close")).to_be_focused()
        app.press("Enter")
        expect(app.dialog()).to_have_count(0)

    app.ask("retry sensor-3", "Retry on sensor-3")
    retried("Retried on 1 device.")
    app.made("retry", {"flag": "fast-boot", "device": "sensor-3", "retried": 1})
    app.ask("retry", "Retry all")
    retried("Retried on 2 devices.")
    app.made("retry", {"flag": "fast-boot", "device": None, "retried": 2})


def test_a_flags_limits_fields_and_owners_are_set(app, seeded):
    app.server.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    team = app.server.api("POST", "/v1/teams", {"name": "Displays"})["id"]
    app.open_flag("new-ui")

    app.ask("limits", "Edit limits")
    app.tab_to(app.dialog().get_by_role("button", name="Add hardware revision"))
    app.press("Enter")
    app.tab_to(app.dialog().get_by_label("Hardware revision 1", exact=True))
    app.type("rev-b")
    app.make("Save", says="No device changes at its next check-in.")
    app.made("set_limits", {"flag": "new-ui", "firmware": [], "hardware": ["rev-b"]})

    app.ask("flag fields", "Edit flag fields")
    app.tab_to(app.dialog().get_by_label("ticket"))
    app.type("FW-212")
    app.make("Save")
    app.made("set_flag_fields", {"flag": "new-ui", "fields": {"ticket": "FW-212"}})

    app.ask("owner", "Add owner")
    app.tab_to(app.dialog().get_by_role("radiogroup").get_by_role("radio", name="Displays"))
    app.press("Space")
    app.make("Add")
    app.made("add_owner", {"flag": "new-ui", "kind": "team", "id": team})
    app.ask("remove displays", "Remove owner Displays")
    app.make("Remove")
    app.made("remove_owner", {"flag": "new-ui", "kind": "team", "id": team})
    # Its button went with it, so the focus is at the top of the page and not nowhere.
    expect(app.page.get_by_role("heading", level=1)).to_be_focused()


def test_a_flag_is_closed_reopened_and_deleted(app, seeded):
    app.open_flag("new-ui")
    outcomes = app.dialog().get_by_role("radio")

    app.ask("close", "Close")
    expect(outcomes.first).to_be_focused()
    app.press("Space")
    app.make("Close as kept")
    app.made("set_state", {"flag": "new-ui", "from": "active", "state": "kept"})
    app.ask("reopen", "Reopen")
    app.make("Reopen")
    app.made("set_state", {"flag": "new-ui", "from": "kept", "state": "active"})
    app.ask("close", "Close")
    expect(outcomes.first).to_be_focused()
    app.press("ArrowDown")
    app.make("Close as dropped")
    app.made("set_state", {"flag": "new-ui", "from": "active", "state": "dropped"})

    # No palette choice is left of what a dropped flag does not take.
    app.find("")
    expect(app.choices("On this page")).to_have_text(["Reopen", "Edit limits", "Add owner", "Edit flag fields", "Delete"])
    app.press("Escape")

    app.server.api("POST", "/v1/flags", {"name": "oops"})
    app.choose("oops", "oops")
    app.heading("oops")
    app.settle()
    app.ask("delete", "Delete")
    app.tab_to(app.dialog().get_by_label("Type oops to confirm"))
    app.type("oops")
    app.make("Delete")
    app.made("delete_flag", {"flag": "oops"})
    app.heading("Flags")
    expect(app.page.get_by_role("heading", level=1)).to_be_focused()


def test_the_other_pages_changes_are_offered_too(app, seeded):
    team = app.server.api("POST", "/v1/teams", {"name": "Radio"})["id"]
    app.sign_in(path="groups/lab", heading="lab")
    expect(app.page.get_by_role("link", name="sensor-1", exact=True)).to_be_visible()
    app.ask("add", "Add devices")
    app.retype(app.dialog().get_by_label("Device IDs"), "sensor-2")
    app.make("Add")
    app.made("add_group_devices", {"group": "lab", "devices": ["sensor-2"]})

    app.choose("sensor-1", "sensor-1")
    app.heading("sensor-1")
    app.settle()
    app.ask("report", "Request report")
    app.make("Request")
    app.made("request_full_report", {"device": "sensor-1"})

    # A team's page offers its changes, once the page is opened by name.
    app.choose("radio", "Radio")
    app.heading("Radio")
    app.settle()
    app.ask("delete team", "Delete team")
    app.make("Delete")
    app.made("delete_team", {"id": team, "name": "Radio"})
    app.heading("Teams")



def test_webhooks_and_decision_hooks_are_registered_and_changed(app, seeded):
    app.sign_in()
    app.choose("webh", "Webhooks")
    app.heading("Webhooks")
    app.settle()
    app.find("")
    expect(app.choices("On this page")).to_have_text(["Register webhook"])
    app.press("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)

    url = "https://hooks.example.net/iof"
    made = app.server.api("POST", "/v1/webhooks", {"url": url, "events": ["flag.created"]})
    app.settle()
    app.page.reload()
    app.press_row()
    app.heading("hooks.example.net")
    app.settle()
    app.ask("delete", "Delete")
    app.make("Delete")
    app.made("delete_webhook", {"id": made["id"]})

    app.server.api("POST", "/v1/decision-hooks", {"url": url, "timeout_ms": 2000, "on_no_answer": "deny"})
    app.choose("decision", "Decision hooks")
    app.heading("Decision hooks")
    expect(app.row(url)).to_be_visible()
    app.settle()
    app.choose("hooks.example", url)
    # A decision hook is named by its host and path, which tell two on one host apart.
    app.heading("hooks.example.net/iof")
    app.settle()
    app.ask("delete decision", "Delete decision hook")
    app.make("Delete")
    app.heading("Decision hooks")
    assert app.logged("delete_decision_hook")[0] == "Ada Admin"
    app.ask("register", "Register decision hook")


def test_a_plugin_is_changed_by_a_system_admin(app, seeded, component):
    app.sign_in()
    app.system_admin(ADMIN)
    app.heading("Flags")
    app.settle()
    app.choose("plug", "Plugins")
    app.heading("Plugins")
    app.settle()
    app.find("")
    expect(app.choices("On this page")).to_have_text(["Install plugin", "Add publisher"])
    app.press("Enter")
    expect(app.dialog()).to_have_accessible_name(re.compile("Install"))
    # A file is chosen in the system's own window, which a browser test hands over at once.
    app.dialog().get_by_label("Component").set_input_files(component)
    app.make("Install")
    app.heading("example")
    app.settle()
    app.find("")
    expect(app.choices("On this page")).to_have_text(
        ["Turn on", "Delete", "Edit grant", "Edit settings", "Edit limits"]
    )
    app.press("Enter")
    expect(app.dialog().get_by_role("button", name="Turn on")).to_be_visible()
    app.press("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)
    app.ask("delete", "Delete")
    app.make("Delete")
    app.heading("Plugins")
    assert app.installed_log("delete_plugin")[0] == "Ada Admin"



def test_device_fields_are_created_and_deleted(app, seeded):
    app.sign_in()
    app.choose("device fiel", "Device fields")
    app.heading("Device fields")
    app.settle()
    app.ask("", "Create device field")
    app.retype(app.dialog().get_by_label("Name"), "site")
    app.make("Create")
    app.made("create_field", {"on": "device", "name": "site"})
    app.ask("delete site", "Delete site")
    app.make("Delete")
    app.made("delete_field", {"on": "device", "name": "site"})


def test_a_schedule_is_paused_resumed_and_stopped(app, schedules_on):
    step = {"percent": 50, "wait_seconds": 3600}
    create = "/v1/plugins/rollout-schedules/actions/create"
    schedules_on.api("POST", create, {"flag": "new-ui", "group": "lab", "steps": [step], "confirmed_percent": 0})
    app.sign_in()
    app.choose("sched", "Rollout schedules")
    app.heading("Rollout schedules")
    expect(app.row("new-ui")).to_be_visible()
    app.settle()
    app.find("")
    expect(app.choices("On this page")).to_have_text(["Create schedule"])
    app.press("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)
    # Edit and Stop are in the row's menu, which the palette offers as it does a button.
    for change, button, action in [("Pause", "Pause", "pause"), ("Resume", "Resume", "resume"), ("Edit", "Save", "edit"), ("Stop", "Stop", "stop")]:
        app.ask(change, f"{change} schedule new-ui for group lab")
        app.make(button)
        app.made("plugin_action", {"flag": "new-ui", "group": "lab", "action": action})
        app.settle()


def test_a_project_is_exported_and_a_file_imported_from_the_palette(app, seeded):
    app.sign_in()
    with app.page.expect_download() as saving:
        app.choose("expo", "Export")
    assert saving.value.suggested_filename == "iof-default.json"
    app.settle()
    app.ask("impo", "Import")
    expect(app.dialog()).to_have_accessible_name(re.compile("Import"))
    app.press("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)
    assert app.page.evaluate(app.pointed) == 0, "a pointer was used"


# The palette.


def test_the_palette_finds_a_flag_a_device_a_group_and_a_page_by_part_of_its_name(app, seeded):
    app.server.api("POST", "/v1/groups", {"name": "sensor-bench"})
    app.sign_in()

    app.find("ens")
    expect(app.palette().get_by_role("status")).to_have_text("3 results")
    expect(app.choices("Devices")).to_have_text([re.compile("^sensor-1"), re.compile("^sensor-2")])
    expect(app.choices("Groups")).to_have_text([re.compile("^sensor-bench")])
    expect(app.chosen()).to_contain_text("sensor-1")
    app.check("palette-found")
    app.press("ArrowDown", "Enter")
    app.heading("sensor-2")
    expect(app.page.get_by_role("heading", level=1)).to_be_focused()
    assert app.page.url == f"{app.server.url}/devices/sensor-2"
    app.settle()

    app.choose("bench", "sensor-bench")
    app.heading("sensor-bench")
    app.settle()
    app.choose("boot", "fast-boot")
    app.heading("fast-boot")
    app.settle()
    app.choose("evic", "Devices")
    app.heading("Devices")
    app.settle()

    app.find("nothing is called this")
    expect(app.palette().get_by_role("status")).to_have_text("Nothing matches.")
    expect(app.choices()).to_have_count(0)
    app.check("palette-empty")


def test_the_palette_offers_the_changes_of_the_page_shown_and_each_page(app, seeded):
    app.open_flag("new-ui")

    app.find("")
    expect(app.choices("On this page")).to_have_text(
        ["Close", "Freeze", "Disable", "Edit limits", "Add device", "Add group"]
        + ["Edit the share of all devices"]
        + ["Turn on for all devices", "Turn off for all devices", "Add owner", "Edit flag fields", "Delete"]
    )
    # As in the rail, schedules are left out where their plugin is not on.
    expect(app.choices("Pages").first).to_have_text("Flags")
    expect(app.choices("Pages").filter(has_text="History")).to_have_count(1)
    expect(app.choices("Pages").filter(has_text="Rollout schedules")).to_have_count(0)
    app.check("palette")

    # It follows the page: someone else freezes the flag, and then disables it.
    look_again = "document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))"
    app.server.api("PUT", "/v1/flags/new-ui/freeze")
    app.page.evaluate(look_again)
    expect(app.choices("On this page").nth(1)).to_have_text("Unfreeze")
    app.server.api("DELETE", "/v1/flags/new-ui/freeze")
    app.server.api("PUT", "/v1/flags/new-ui/disable")
    app.page.evaluate(look_again)
    expect(app.choices("On this page").nth(1)).to_have_text("Enable")
    app.press("Escape")
    expect(app.palette()).to_have_count(0)


def test_the_palette_offers_a_viewer_no_change_and_nothing_they_may_not_find(app, seeded):
    app.sign_in(VIEWER)
    app.find("e")
    expect(app.choices("Devices").first).to_be_visible()
    # An export only reads.
    expect(app.choices("On this page")).to_have_text(["Export"])
    app.press("Escape")


def test_the_palette_searches_the_server_for_a_few_once_typing_rests_and_is_silent_closed(app, server):
    for number in range(12):
        server.api("POST", "/v1/flags", {"name": f"sampler-{number:02}"})
    for number in range(7):
        server.check_in(f"sampler-unit-{number}", [], {})
    app.sign_in()
    asked = []
    finds = re.compile(r"/api/v1/(flags|devices|groups)\?.*limit=5$")
    app.page.on("request", lambda request: finds.search(request.url) and asked.append(request.url))

    app.find("sampler")
    expect(app.choices("Flags")).to_have_count(6)
    expect(app.choices("Flags").last).to_have_text("All 12 flags")
    expect(app.choices("Devices").last).to_have_text("All 7 devices")
    app.settle()
    # One search of each kind, however many keys were pressed.
    assert len(asked) == 3, asked
    app.page.evaluate("document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))")
    app.settle()
    assert len(asked) == 3, "what was found was read again"

    # End, not ArrowUp: the choice first chosen is the first of whichever search answered
    # first, so the one above it is not always the last.
    app.press("End")
    expect(app.chosen()).to_have_text("All 7 devices")
    app.press("Enter")
    app.heading("Devices")
    expect(app.shown()).to_have_text("7 of 7 devices")
    expect(app.page.get_by_label("Search")).to_have_value("sampler")
    app.settle()
    app.choose("sampler", "All 12 flags")
    app.heading("Flags")
    assert urllib.parse.urlsplit(app.page.url).query == "show=all&q=sampler"
    app.settle()
    before = len(asked)
    app.page.evaluate("document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))")
    app.settle()
    assert len(asked) == before, "the palette searched while closed"


def test_a_search_that_fails_is_said_and_the_rest_still_found(app, seeded):
    app.sign_in()
    url = f"{app.server.url}/api/v1/devices?q=lab&limit=5"
    app.watch.expect_refusal(url, 500)
    app.page.route("**/api/v1/devices?*limit=5*", lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))

    app.find("lab")

    expect(app.palette().get_by_role("alert")).to_have_text("Devices: the database is gone")
    expect(app.choices("Groups")).to_have_count(1)


def test_the_palette_stays_in_the_project_and_goes_to_another(app, server):
    server.api("POST", "/v1/projects", {"name": "meters"})
    server.api("POST", "/v1/flags", {"name": "meter-only"}, project="meters")
    app.sign_in()
    app.system_admin(ADMIN)
    app.heading("Flags")
    app.settle()

    app.find("meter")
    expect(app.choices("Projects")).to_have_text(["meters"])
    expect(app.palette().get_by_role("status")).to_have_text("1 result")
    app.press("Enter")
    expect(app.names()).to_have_text(["meter-only"])
    app.settle()
    app.choose("only", "meter-only")
    app.heading("meter-only")
    assert app.page.url == f"{server.url}/flags/meter-only?project=meters"
    app.settle()

    # And back to the project the URL does not name.
    app.choose("project", "default")
    app.heading("Flags")
    expect(app.page.get_by_role("main")).to_contain_text("No active flags.")
    assert app.page.url == f"{server.url}/flags"


def test_what_was_found_stays_until_the_next_answer_and_so_does_what_is_chosen(app, server):
    for number in range(12):
        server.api("POST", "/v1/flags", {"name": f"sampler-{number:02}"})
    app.sign_in()
    app.find("sampler")
    expect(app.choices("Flags")).to_have_count(6)
    app.settle()
    held = []
    app.page.route(re.compile(r"/api/v1/flags\?.*limit=5$"), lambda route: held.append(route))
    status = app.palette().get_by_role("status")

    def asked():
        """The search has left, and has no answer yet."""
        for _ in range(250):
            if held:
                return
            app.page.wait_for_timeout(20)
        raise AssertionError("nothing was searched for")

    def answer():
        asked()
        held.pop().continue_()
        expect(status).not_to_have_text("Searching…")

    app.type("-0")
    asked()
    expect(status).to_have_text("Searching…")
    expect(app.choices("Flags")).to_have_text([f"sampler-0{number}" + "Off" for number in range(5)])
    app.press("ArrowDown", "ArrowDown")
    expect(app.chosen()).to_contain_text("sampler-02")
    answer()
    expect(app.choices("Flags").last).to_have_text("All 10 flags")
    expect(app.chosen()).to_contain_text("sampler-02")

    # What no longer fits is gone at once, with no answer.
    app.type("7")
    expect(app.choices("Flags")).to_have_count(0)
    answer()
    expect(app.chosen()).to_contain_text("sampler-07")

    # The wider search has five before it, and Enter still opens what is shown as chosen.
    app.press("Backspace")
    asked()
    expect(app.chosen()).to_contain_text("sampler-07")
    answer()
    expect(app.choices("Flags").last).to_have_text("All 10 flags")
    expect(app.choices("Flags")).to_have_count(7)
    expect(app.chosen()).to_contain_text("sampler-07")
    app.press("Enter")
    app.heading("sampler-07")


def test_the_palette_gives_the_focus_back_and_waits_for_an_open_dialog(app, seeded):
    app.sign_in()
    app.press("j")
    link = app.row("fast-boot").get_by_role("link")
    expect(link).to_be_focused()
    app.find("x")
    app.press("Escape")
    expect(app.palette()).to_have_count(0)
    expect(link).to_be_focused()
    # The browser closes a dialog before the application hears of it.
    expect(app.page.locator("dialog")).to_have_count(0)
    app.find("x")
    app.press("Control+k")
    expect(app.palette()).to_have_count(0)

    app.ask("create", "Create flag")
    app.press("Control+k")
    expect(app.dialog()).to_have_count(1)
    expect(app.palette()).to_have_count(0)
    app.press("Escape")
    expect(app.button("Create")).to_be_focused()


def test_a_key_pressed_right_after_escape_opens_what_it_asks_for(app, seeded):
    app.sign_in()
    # A slow computer: the page is at work as Escape is let go of, so the next key is there
    # before what the browser does after Escape, such as saying that the dialog closed.
    app.page.evaluate(
        """() => {
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = () => { for (const end = performance.now() + 200; performance.now() < end; ); };
            addEventListener("keydown", (event) => event.key === "Escape" && port2.postMessage(0), true);
        }"""
    )
    shortcuts = app.page.get_by_role("dialog", name="Keyboard shortcuts")
    for key, opened in [("Control+k", app.palette()), ("?", shortcuts)]:
        app.press(key)
        expect(opened).to_be_visible()
        for _ in range(3):
            app.press("Escape", key)
            # Once every event of both keys has been heard.
            app.page.evaluate("new Promise((done) => requestAnimationFrame(() => setTimeout(done, 50)))")
            expect(opened).to_be_visible(timeout=2000)
        app.press("Escape")
        expect(app.dialog()).to_have_count(0)


def test_the_palette_opens_from_the_rail_and_closes_at_a_press_outside(app, seeded):
    """This one is of the pointer."""
    app.sign_in()
    app.page.get_by_role("button", name="Find").click()
    expect(app.palette().get_by_role("combobox")).to_be_focused()
    app.page.mouse.click(5, 5)
    expect(app.palette()).to_have_count(0)
    expect(app.page.get_by_role("button", name="Find")).to_be_focused()
    app.page.get_by_role("button", name="Find").click()
    app.type("boot")
    app.choices("Flags").first.click()
    app.heading("fast-boot")


# The single keys.


def test_a_list_is_searched_moved_in_and_left_by_single_keys(app, seeded):
    app.sign_in()
    links = app.names()

    app.press("j")
    expect(links.nth(0)).to_be_focused()
    app.press("j")
    expect(links.nth(1)).to_be_focused()
    app.press("j")
    expect(links.nth(1)).to_be_focused()
    app.check("row")
    app.press("k")
    expect(links.nth(0)).to_be_focused()
    app.press("j", "Enter")
    app.heading("new-ui")
    expect(app.page.get_by_role("heading", level=1)).to_be_focused()
    app.settle()

    # Back where the person was, in the list as they had it.
    app.press("Escape")
    app.heading("Flags")
    app.settle()
    app.press("j")
    expect(links.nth(1)).to_be_focused()

    app.press("/")
    search = app.page.get_by_label("Search")
    expect(search).to_be_focused()
    # These are letters of a search, and no shortcuts.
    app.type("jk?/")
    expect(search).to_have_value("jk?/")
    expect(app.dialog()).to_have_count(0)
    app.press("/", "Control+a")
    app.type("boot")
    expect(links).to_have_text(["fast-boot"])
    app.press("Escape")
    expect(search).not_to_be_focused()
    expect(search).to_have_value("boot")
    app.press("j", "Enter")
    app.heading("fast-boot")
    app.settle()
    app.press("Escape")
    app.heading("Flags")
    assert app.page.url == f"{app.server.url}/flags?q=boot"


def test_escape_goes_to_the_list_from_a_page_opened_by_its_url(app, seeded):
    app.open_flag("new-ui")
    app.open("flags/new-ui")
    app.heading("new-ui")
    app.settle()
    app.press("Escape")
    app.heading("Flags")


@pytest.mark.parametrize(
    "path, heading",
    [
        ("devices", "Devices"),
        ("groups", "Groups"),
        ("device-fields", "Device fields"),
        # It lists nothing until it is told what is stale.
        ("stale?active=0", "Stale flags"),
        ("history", "History"),
        ("access", "Access"),
        ("teams", "Teams"),
        ("webhooks", "Webhooks"),
    ],
)
def test_each_list_page_has_the_keys(app, seeded, path, heading):
    for name in ["Displays", "Radio"]:
        app.server.api("POST", "/v1/teams", {"name": name})
        app.server.api("POST", "/v1/groups", {"name": name})
        app.server.api("POST", "/v1/fields", {"on": "device", "name": name.lower()})
        url = f"https://{name}.example.net".lower()
        app.server.api("POST", "/v1/webhooks", {"url": url, "events": ["flag.created"]})
    app.sign_in(path=path, heading=heading)
    rows = app.page.locator("main tbody tr")
    expect(rows.nth(1)).to_be_visible()

    def here(row):
        expect(row.locator(":focus").or_(row.and_(app.focused()))).to_have_count(1)

    app.press("j")
    here(rows.nth(0))
    app.press("j")
    here(rows.nth(1))
    app.press("k")
    here(rows.nth(0))
    app.press("/")
    boxes = app.page.get_by_label("Search")
    if boxes.count():
        expect(boxes.first).to_be_focused()


def test_enter_shows_the_detail_of_a_change_and_the_keys_pass_over_it(app, seeded):
    app.sign_in(path="history", heading="History")
    details = app.page.get_by_role("button", name=re.compile("^Detail of change"))
    expect(details.nth(1)).to_be_visible()
    app.press("j", "Enter")
    expect(details.nth(0)).to_be_focused()
    expect(details.nth(0)).to_have_attribute("aria-expanded", "true")
    app.press("j")
    expect(details.nth(1)).to_be_focused()
    app.press("k")
    expect(details.nth(0)).to_be_focused()


def test_the_rows_start_at_the_end_the_key_comes_from(app, seeded):
    """In a log where some rows have a link and some have none."""
    app.server.api("POST", "/v1/teams", {"name": "Radio"})
    for name in ["newer", "newest"]:
        app.server.api("POST", "/v1/flags", {"name": name})
    details = app.page.get_by_role("button", name=re.compile("^Detail of change"))

    def log():
        app.heading("History")
        expect(details.nth(1)).to_be_visible()
        app.settle()

    app.sign_in(path="history", heading="History")
    log()
    app.press("j")
    expect(details.first).to_be_focused()
    app.page.reload()
    log()
    app.press("k")
    expect(details.last).to_be_focused()

    # Only the list gone back to starts at what was left, and only once.
    app.choose("flags", "Flags")
    app.heading("Flags")
    app.choose("new-ui", "new-ui")
    app.heading("new-ui")
    app.settle()
    app.press("Escape")
    app.heading("Flags")
    app.settle()
    app.press("j")
    expect(app.row("new-ui").get_by_role("link")).to_be_focused()
    app.press("/", "Escape", "j")
    expect(app.names().first).to_be_focused()

    app.choose("new-ui", "new-ui")
    app.heading("new-ui")
    app.settle()
    app.press("Escape")
    app.heading("Flags")
    app.settle()
    app.choose("history", "History")
    log()
    app.press("j")
    expect(details.first).to_be_focused()


def test_a_key_held_down_does_one_thing_but_for_moving(app, seeded):
    app.sign_in()
    app.press("j", "Enter")
    app.heading("fast-boot")
    app.settle()
    app.ask("disable", "Disable")
    # A second `down` with no `up` between is a repeat.
    app.page.keyboard.down("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)
    app.page.keyboard.down("Escape")
    app.page.keyboard.up("Escape")
    app.settle()
    app.press("?")
    expect(app.dialog()).to_be_visible()
    app.press("Escape")
    expect(app.page.locator("dialog")).to_have_count(0)
    app.heading("fast-boot")

    app.press("Escape")
    app.heading("Flags")
    app.settle()
    app.page.reload()
    app.heading("Flags")
    app.settle()
    app.page.keyboard.down("j")
    app.page.keyboard.down("j")
    app.page.keyboard.up("j")
    expect(app.names().nth(1)).to_be_focused()


def test_the_search_key_goes_to_the_list_the_person_is_in(app, seeded):
    app.sign_in(path="access", heading="Access")
    expect(app.shown("Keys")).to_be_visible()
    app.settle()
    app.press("/")
    expect(app.page.get_by_label("Search").nth(0)).to_be_focused()
    app.press("Escape")
    app.tab_to(app.page.get_by_role("link", name="ci-script", exact=True))
    app.press("/")
    expect(app.page.get_by_label("Search").nth(1)).to_be_focused()


def test_the_shortcuts_are_listed_and_do_nothing_under_a_dialog(app, seeded):
    app.sign_in()
    app.press("?")
    listed = app.page.get_by_role("dialog", name="Keyboard shortcuts")
    for key in ["Ctrl K", "/", "J", "K", "Enter", "Escape", "?"]:
        expect(listed.get_by_role("term").filter(has_text=re.compile(f"^{re.escape(key)}$"))).to_have_count(1)
    app.check("shortcuts")
    app.press("j", "/", "?")
    expect(app.dialog()).to_have_count(1)
    expect(listed.get_by_role("button", name="Close")).to_be_focused()
    app.press("Enter")
    expect(app.dialog()).to_have_count(0)


def test_the_single_keys_are_turned_off_in_settings_and_stay_off(app, seeded):
    app.sign_in()
    settings = app.page.get_by_role("button", name="Preferences")
    item = app.page.get_by_role("menuitemcheckbox", name="Single-key shortcuts")

    def pick(item):
        # The menu moves the focus a moment after a key, so each move is waited for. It opens
        # on its first item, or on itself where a mouse rests over the page.
        menu = app.page.get_by_role("menu")
        items = menu.locator("[role^=menuitem]")
        expect(menu.and_(app.page.locator(":focus")).or_(items.first.and_(app.page.locator(":focus")))).to_be_visible()
        for _ in range(items.count()):
            if item.evaluate("item => item === document.activeElement"):
                break
            here = app.page.evaluate_handle("document.activeElement")
            app.press("ArrowDown")
            app.page.wait_for_function("here => here !== document.activeElement", arg=here)
        expect(item).to_be_focused()
        app.press("Enter")
        expect(app.page.get_by_role("menu")).to_have_count(0)

    def toggle():
        app.tab_to(settings)
        app.press("Enter")
        pick(item)

    toggle()
    for _ in range(2):
        app.press("j", "/", "?")
        expect(app.dialog()).to_have_count(0)
        expect(app.page.locator("main :focus").locator("xpath=self::a|self::input")).to_have_count(0)
        app.settle()
        app.page.reload()
        app.heading("Flags")
        app.settle()
    # The palette's key types nothing, so it stays.
    app.choose("boot", "fast-boot")
    app.heading("fast-boot")
    app.settle()
    app.press("Escape")
    app.heading("fast-boot")

    # The list of them says so, and is still reached from the menu.
    app.tab_to(settings)
    app.press("Enter")
    expect(item).not_to_be_checked()
    # An open menu is left before the palette is opened.
    app.press("Control+k")
    expect(app.page.locator("dialog")).to_have_count(0)
    # As in test_app.py: an open menu hides the page behind it, and holds the focus.
    app.check("settings", without=["aria-hidden-focus"])
    pick(app.page.get_by_role("menuitem", name="Show shortcuts"))
    expect(app.dialog()).to_contain_text("Only Ctrl K works")
    app.press("Escape")
    expect(settings).to_be_focused()

    toggle()
    app.press("?")
    expect(app.dialog()).to_contain_text("can be turned off in Preferences")


def test_a_team_a_person_a_key_and_a_decision_hook_are_found_by_name(app, seeded):
    url = "https://decide.example.net/iof"
    team = app.server.api("POST", "/v1/teams", {"name": "Radio"})["id"]
    hook = app.server.api("POST", "/v1/decision-hooks", {"url": url, "timeout_ms": 2000, "on_no_answer": "deny"})["id"]
    app.sign_in()
    app.settle()
    keys = app.server.api("GET", "/v1/keys")["keys"]
    key = next(each["id"] for each in keys if each["name"] == "ci-script")
    person = app.id_of(ADMIN)

    for typed, choice, heading, path in [
        ("radio", "Radio", "Radio", f"/teams/{team}"),
        ("ada", "Ada Admin", "Ada Admin", f"/people/{person}"),
        ("ci-scr", "ci-script", "ci-script", f"/keys/{key}"),
        ("decide.example", url, "decide.example.net/iof", f"/decision-hooks/{hook}"),
    ]:
        app.choose(typed, choice)
        app.heading(heading)
        app.settle()
        assert urllib.parse.urlparse(app.page.url).path == path
