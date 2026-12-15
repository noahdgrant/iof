"""Import and export in the web application (design/ui.md, "Import and export"): a file is
shown as what it would change, and imported only as it was shown."""
import json
import re

import pytest
from playwright.sync_api import expect

from people import ADMIN, VIEWER
from server import CONFIRMED, ON_TRIAL


def written(**parts):
    """A file of `parts`, a value to a line, as an export is written."""
    return json.dumps({"version": 1, **parts}, indent=2) + "\n"


def pick(app, text, name="fleet.json"):
    """Chooses a file in the open dialog."""
    app.dialog().get_by_label("Choose a file").set_input_files(
        {"name": name, "mimeType": "application/json", "buffer": text.encode()}
    )


def start(app, text):
    app.button("Import").click()
    pick(app, text)
    expect(app.page.get_by_role("dialog", name="Import fleet.json")).to_be_visible()


def section(app, title):
    """The part of the changes under a heading that holds `title`."""
    return app.dialog().get_by_role("region", name=title)


# What asks for the devices each flag is set for more and off for, once the changes are shown.
COUNTS = "**/api/v1/import/preview/counts?*"


def counted(app):
    """The line that says how many flags turn on or off, once the devices are counted."""
    said = app.dialog().get_by_role("status")
    expect(said).to_have_text(re.compile("^(No flag turns|[0-9,]+ flags? turns?) o(n|ff)"))
    return said


def hold(app, pattern):
    """Keeps the next request for `pattern` from the server, and gives the list that holds it."""
    held = []
    app.page.route(pattern, lambda route: held.append(route), times=1)
    return held


def arrived(app, held):
    """Waits until the held request has reached the browser's route. The dialog says it is
    counting before it asks, and Python hears of the request only while Playwright works."""
    for _ in range(500):
        if held:
            return
        app.page.wait_for_timeout(20)
    raise AssertionError("the request was never made")


def state(server, project=None):
    return server.api("GET", "/v1/export", project=project)


def imports(server):
    return server.api("GET", "/v1/change-log?action=import")["entries"]


@pytest.fixture
def fleet(seeded):
    """Flags in each state a file can meet: on for some, closed, and disabled."""
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "10%"})
    seeded.api("PUT", "/v1/flags/fast-boot/settings/all", {"value": "on"})
    for name in ["old-radio", "night-mode", "beacon"]:
        seeded.api("POST", "/v1/flags", {"name": name, "description": ""})
    seeded.api("PUT", "/v1/flags/night-mode/disable")
    seeded.api("PUT", "/v1/flags/old-radio/settings/all", {"value": "on"})
    seeded.check_in("sensor-3", ["old-radio"], {"old-radio": CONFIRMED}, firmware="1.3.0")
    seeded.check_in("sensor-4", ["old-radio"], {"old-radio": ON_TRIAL}, firmware="1.4.0")
    return seeded


FLEET = written(
    fields=[{"on": "flag", "name": "ticket"}],
    groups=[{"name": "lab", "devices": ["sensor-2", "sensor-3"]}, {"name": "oslo", "match": {"site": "oslo"}}],
    flags=[
        {"name": "new-ui", "description": "The new display", "settings": {"all_devices": "25%", "groups": {"oslo": "on"}}},
        {"name": "fast-boot", "settings": {"all_devices": "off"}},
        {"name": "old-radio", "state": "dropped"},
        {"name": "night-mode", "settings": {"all_devices": "on"}},
        {"name": "eco-mode", "description": "Sleeps longer"},
    ],
    devices=[{"id": "sensor-1", "fields": {"site": "oslo"}}, {"id": "not-yet-here", "fields": {"site": "oslo"}}],
)


@pytest.mark.changes("POST /v1/import")
def test_a_file_is_shown_confirmed_and_imported_as_one_entry(app, fleet):
    app.sign_in()
    before = state(fleet)
    held = hold(app, COUNTS)
    app.button("Import").click()
    app.check("choose")
    pick(app, FLEET)

    # The changes are there to be read, and confirmed, while the devices are counted.
    expect(app.dialog().get_by_role("status")).to_have_text("Counting devices…")
    expect(app.dialog().get_by_role("button", name="Import", exact=True)).to_be_enabled()
    off, on = section(app, "2 flags are set for fewer"), section(app, "1 flag is set for more")
    expect(off).to_contain_text("Off for all devices")
    expect(off).to_contain_text("Closed as dropped")
    expect(on).to_contain_text("25% of all devices, was 10%")
    expect(on).to_contain_text("On for group oslo")
    expect(section(app, "1 flag stays disabled")).to_contain_text("night-mode")
    expect(app.dialog()).to_contain_text("The file makes 12 changes, all together or none")
    in_short = ["2 set for fewer", "1 set for more", "1 stays disabled", "1 new flag", "1 other flag change", "2 groups", "2 devices", "1 new field"]
    expect(app.dialog().get_by_role("list", name="In short").get_by_role("listitem")).to_have_text(in_short)
    expect(section(app, "1 new flag")).to_contain_text("eco-mode")
    expect(section(app, "2 groups are new or hold other devices")).to_contain_text("Removes 1 device: sensor-1")
    expect(section(app, "2 devices get field values")).to_contain_text("oslo on 2 devices")
    expect(section(app, "1 new field")).to_contain_text("ticket")
    app.check("counting")

    # Counted, each flag stays where it is. The one device that declares fast-boot reverted
    # it, so it has nothing to lose.
    held[0].continue_()
    expect(counted(app)).to_have_text("1 flag turns off on devices and 1 turns on.")
    expect(off.get_by_role("listitem").filter(has_text="fast-boot")).to_contain_text("Turns on or off for no device")
    expect(off).to_contain_text("Turns off on 2 devices")
    expect(off).to_contain_text("2 devices declare it")
    expect(off.get_by_role("list", name="Devices by firmware version")).to_contain_text("1.3.0")
    expect(on).to_contain_text("Turns on for 1 device")
    expect(app.dialog().get_by_role("list", name="In short").get_by_role("listitem")).to_have_text(in_short)
    app.check("changes")
    # Seen, and not yet confirmed: nothing is applied.
    assert state(fleet) == before
    assert imports(fleet) == []
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(app.dialog()).to_have_count(0)
    expect(app.button("Import")).to_be_focused()
    app.settle()
    assert state(fleet) == before

    start(app, FLEET)
    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.dialog()).to_contain_text("Imported. The change log has the 12 changes in one entry.")
    app.settle()
    app.check("imported")
    app.confirm("Close")
    expect(app.names()).to_have_text(["beacon", "eco-mode", "fast-boot", "new-ui", "night-mode"])

    [entry] = imports(fleet)
    assert entry["by"] == "Ada Admin"
    assert entry["detail"]["flags"] == ["eco-mode", "fast-boot", "new-ui", "night-mode", "old-radio"]
    changes = entry["detail"]["changes"]
    assert len(changes) == 12
    assert {"action": "set_setting", "flag": "new-ui", "scope": "all", "from": "10%", "value": "25%"} in changes
    now = state(fleet)
    flags = {flag["name"]: flag for flag in now["flags"]}
    assert flags["new-ui"]["settings"] == {"all_devices": "25%", "groups": {"lab": "on", "oslo": "on"}}
    assert flags["old-radio"]["state"] == "dropped"
    # What the file leaves out stays as it was.
    assert flags["beacon"] == next(flag for flag in before["flags"] if flag["name"] == "beacon")
    assert flags["night-mode"]["disabled"]


def test_a_file_closes_a_flag_as_kept_and_reopens_one_saying_what_turns_on_and_off(app, fleet):
    fleet.api("PUT", "/v1/flags/old-radio/state", {"state": "kept"})
    app.sign_in()
    start(app, written(flags=[{"name": "new-ui", "state": "kept"}, {"name": "old-radio", "state": "active"}]))

    counted(app)
    on = section(app, "1 flag is set for more")
    expect(on).to_contain_text("Turns on for 1 device")
    expect(on).to_contain_text("Closed as kept")
    expect(on).to_contain_text("Firmware without the flag runs the behaviour with no automatic revert")
    expect(section(app, "1 flag is set for different devices")).to_contain_text("Reopened")
    app.check("closed-and-reopened")
    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.dialog()).to_contain_text("Imported.")
    app.settle()
    app.confirm("Close")

    [entry] = imports(fleet)
    assert entry["detail"]["changes"] == [
        {"action": "set_state", "flag": "new-ui", "from": "active", "state": "kept", "devices": 2},
        {"action": "set_state", "flag": "old-radio", "from": "kept", "state": "active", "devices": 2},
    ]


def test_a_refused_file_is_named_by_its_line_and_changes_nothing(app, fleet):
    app.sign_in()
    before = state(fleet)
    app.watch.expect_refusal(f"{fleet.url}/api/v1/import/preview", 400)
    wrong = FLEET.replace('"oslo": "on"', '"olso": "on"')
    line = next(number for number, text in enumerate(wrong.splitlines(), 1) if "olso" in text)

    start(app, wrong)

    expect(app.dialog().get_by_role("alert")).to_have_text(f'line {line}: no group is named "olso", in the project or in the file')
    at_fault = app.dialog().get_by_role("list", name="The file there").locator("[aria-current]")
    expect(at_fault).to_contain_text(f"{line}")
    expect(at_fault).to_contain_text('"olso": "on"')
    expect(app.dialog().get_by_role("button", name="Import", exact=True)).to_have_count(0)
    app.check("refused")

    # What is no JSON is refused the same way.
    app.dialog().get_by_role("button", name="Choose another file").click()
    pick(app, '{\n  "version": 1,\n  "flags": [\n}\n')
    expect(app.dialog().get_by_role("alert")).to_contain_text("line 4")

    # The file, corrected, is chosen again.
    app.dialog().get_by_role("button", name="Choose another file").click()
    pick(app, FLEET)
    counted(app)
    app.settle()
    assert state(fleet) == before
    assert imports(fleet) == []


def test_a_project_that_changed_is_compared_again_before_anything_is_imported(app, fleet):
    app.sign_in()
    with app.page.expect_response("**/api/v1/import/preview") as answer:
        start(app, written(flags=[{"name": "new-ui", "settings": {"all_devices": "25%"}}]))
    expect(section(app, "1 flag is set for more")).to_contain_text("25% of all devices, was 10%")
    app.settle()
    digest = answer.value.json()["digest"]

    fleet.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "50%"})
    app.watch.expect_refusal(f"{fleet.url}/api/v1/import?expected={digest}", 409)
    app.dialog().get_by_role("button", name="Import", exact=True).click()

    expect(app.dialog()).to_contain_text("The project changed after this was shown, so nothing was imported.")
    expect(section(app, "1 flag is set for fewer")).to_contain_text("25% of all devices, was 50%")
    # The same once its devices are counted, of which the change turns it off on none.
    counted(app)
    expect(section(app, "1 flag is set for fewer")).to_contain_text("25% of all devices, was 50%")
    app.check("changed-meanwhile")
    assert imports(fleet) == []
    assert fleet.api("GET", "/v1/flags/new-ui")["settings"]["all_devices"] == "50%"

    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.dialog()).to_contain_text("Imported.")
    app.settle()
    [entry] = imports(fleet)
    assert entry["detail"]["changes"] == [{"action": "set_setting", "flag": "new-ui", "scope": "all", "from": "50%", "value": "25%"}]


def test_a_project_that_changed_beneath_the_same_changes_is_confirmed_again(app, fleet):
    app.sign_in()
    with app.page.expect_response("**/api/v1/import/preview") as answer:
        start(app, written(flags=[{"name": "beacon", "settings": {"groups": {"lab": "50%"}}}]))
    app.settle()
    reads = section(app, "1 flag is set for different devices")
    expect(reads).to_contain_text("50% of group lab")

    # The file asks for the same, but the group had the flag off and now has it on.
    fleet.api("PUT", "/v1/flags/beacon/settings/all", {"value": "on"})
    app.watch.expect_refusal(f"{fleet.url}/api/v1/import?expected={answer.value.json()['digest']}", 409)
    confirm = app.dialog().get_by_role("button", name="Import", exact=True)
    confirm.click()
    expect(app.dialog()).to_contain_text("The project changed after this was shown, so nothing was imported. The changes are the same")
    expect(reads).to_contain_text("50% of group lab")
    expect(app.dialog().get_by_role("alert")).to_have_count(0)
    assert imports(fleet) == []

    confirm.click()
    expect(app.dialog()).to_contain_text("Imported.")
    app.settle()
    assert len(imports(fleet)) == 1


def test_counts_only_add_to_what_is_being_read(app, fleet):
    """Someone reads with a list opened and the focus in it as the counts come: a flag that
    turns on nowhere, one that does, and one the file does not name."""
    devices = [f"d-{number:02}" for number in range(60)]
    fleet.api("PUT", "/v1/groups/lab/devices", {"devices": ["sensor-1", *devices]})
    fleet.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "off"})
    app.sign_in()
    held = hold(app, COUNTS)
    flags = [{"name": "beacon", "settings": {"all_devices": "on"}}, {"name": "old-radio", "state": "dropped"}]
    start(app, written(groups=[{"name": "lab", "devices": ["sensor-2"]}], flags=flags))
    expect(app.dialog().get_by_role("status")).to_have_text("Counting devices…")
    arrived(app, held)
    lab = section(app, "1 group is new or holds other devices")
    lab.get_by_role("button", name="58 more").press("Enter")
    more = lab.get_by_role("button", name="8 more")
    expect(more).to_be_focused()
    headings = app.dialog().get_by_role("heading", level=3)
    before = headings.all_inner_texts()
    # The very elements, so one that was drawn anew is found out.
    rows = app.dialog().get_by_role("region", name="Changes").locator("li").element_handles()

    held[0].continue_()
    expect(counted(app)).to_have_text("2 flags turn off on devices and 1 turns on, 1 only through its groups.")
    assert headings.all_inner_texts()[:-1] == before
    assert all(row.evaluate("row => row.isConnected") for row in rows)
    expect(more).to_be_focused()
    expect(section(app, "1 flag is set for more")).to_contain_text("Turns on or off for no device: none declares it")
    expect(section(app, "1 flag is set for fewer")).to_contain_text("Turns off on 2 devices")
    through = section(app, "1 flag changes through its groups")
    expect(through).to_contain_text("new-ui")
    expect(through).to_contain_text("Turns on for 1 device and off on 1 device")
    through.scroll_into_view_if_needed()
    app.check("through-a-group")


def test_an_import_need_not_wait_for_the_devices_to_be_counted(app, fleet):
    app.sign_in()
    held = hold(app, COUNTS)
    start(app, written(flags=[{"name": "beacon", "settings": {"all_devices": "on"}}]))
    expect(app.dialog().get_by_role("status")).to_have_text("Counting devices…")
    arrived(app, held)
    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.dialog()).to_contain_text("The change log has the change in one entry.")
    # What is no longer waited for is given up, so the server stops counting.
    app.settle()
    assert len(held) == 1
    assert [entry["detail"]["flags"] for entry in imports(fleet)] == [["beacon"]]


def test_devices_that_could_not_be_counted_are_said_to_be_and_counted_again(app, fleet):
    app.sign_in()

    def give_up(route):
        app.watch.expect_refusal(route.request.url, 504)
        route.fulfill(status=504, content_type="text/html", body="<h1>504 Gateway Time-out</h1>")

    app.page.route(COUNTS, give_up)
    start(app, FLEET)
    said = app.dialog().get_by_role("status")
    expect(said).to_contain_text("The devices could not be counted.")
    expect(said).to_contain_text("only a 504 on the way to it")
    # What the file changes is as true as it was.
    expect(section(app, "2 flags are set for fewer")).to_contain_text("Closed as dropped")
    expect(app.dialog().get_by_role("button", name="Import", exact=True)).to_be_enabled()
    app.check("not-counted")

    app.page.unroute(COUNTS)
    app.button("Count again").press("Enter")
    expect(counted(app)).to_be_focused()
    expect(section(app, "2 flags are set for fewer")).to_contain_text("Turns off on 2 devices")
    expect(app.button("Count again")).to_have_count(0)


def test_a_project_that_changes_while_its_devices_are_counted_is_compared_again(app, fleet):
    app.sign_in()
    held = hold(app, COUNTS)
    start(app, written(flags=[{"name": "new-ui", "settings": {"all_devices": "25%"}}]))
    expect(section(app, "1 flag is set for more")).to_contain_text("25% of all devices, was 10%")
    expect(app.dialog().get_by_role("status")).to_have_text("Counting devices…")
    arrived(app, held)

    fleet.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "100%"})
    app.watch.expect_refusal(held[0].request.url, 409)
    held[0].continue_()

    notice = app.dialog().get_by_text("The project changed while its devices were counted.")
    expect(notice).to_be_focused()
    counted(app)
    expect(app.dialog()).to_contain_text("25% of all devices, was on")
    app.check("changed-while-counting")
    assert imports(fleet) == []


def test_someone_who_may_not_see_devices_is_told_so_and_not_refused(app, fleet):
    fleet.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set-all", "flags.close", "groups.manage"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    app.heading("Flags")
    app.settle()
    asked = []
    app.page.on("request", lambda request: "/preview/counts" in request.url and asked.append(request.url))
    start(app, written(flags=[{"name": "old-radio", "state": "dropped"}]))
    expect(app.dialog().get_by_role("status")).to_have_text("Your role can't see devices, so how many get or lose a flag is not shown.")
    expect(section(app, "1 flag is set for fewer")).to_contain_text("Closed as dropped")
    expect(app.dialog()).not_to_contain_text("2 devices")
    app.check("no-devices-read")
    app.settle()
    assert asked == []


def test_an_answer_that_is_lost_is_followed_by_what_is_still_to_change(app, fleet):
    app.sign_in()
    start(app, written(groups=[{"name": "south"}]))
    expect(section(app, "1 group is new")).to_be_visible()

    def lose(route):
        route.fetch()
        route.abort()

    app.page.route("**/api/v1/import?*", lose)
    app.page.on("request", lambda request: "/v1/import?" in request.url and app.watch.expect_lost(request.url))
    app.dialog().get_by_role("button", name="Import", exact=True).click()

    expect(app.dialog()).to_contain_text("No answer came back, so the import may have been made, or still be under way.")
    expect(app.dialog()).to_contain_text("The project is already as the file says")
    expect(app.dialog().get_by_role("button", name="Import", exact=True)).to_have_count(0)
    app.settle()
    assert len(imports(fleet)) == 1


def start_an_import_a_proxy_loses(app):
    """Shows a file whose import will be made, while a proxy before the server stops waiting
    for it."""

    def give_up(route):
        app.watch.expect_refusal(route.request.url, 504)
        route.fetch()
        route.fulfill(status=504, content_type="text/html", body="<h1>504 Gateway Time-out</h1>")

    app.page.route("**/api/v1/import?*", give_up)
    start(app, written(groups=[{"name": "south"}]))
    expect(section(app, "1 group is new")).to_be_visible()


def test_a_gateways_error_is_an_answer_that_is_lost(app, fleet):
    app.sign_in()
    start_an_import_a_proxy_loses(app)
    app.dialog().get_by_role("button", name="Import", exact=True).click()

    expect(app.dialog()).to_contain_text("No answer came back, so the import may have been made, or still be under way.")
    expect(app.dialog()).to_contain_text("The project is already as the file says")
    expect(app.dialog().get_by_role("alert")).to_have_count(0)
    app.settle()
    assert len(imports(fleet)) == 1


def test_an_import_made_after_all_is_not_said_to_be_undone(app, fleet):
    app.sign_in()
    # The proxy gives up before the server has begun.
    with app.page.expect_response("**/api/v1/import/preview") as answer:
        start(app, written(groups=[{"name": "south"}]))
    url = f"{fleet.url}/api/v1/import?expected={answer.value.json()['digest']}"
    app.watch.expect_refusal(url, 504)
    app.page.route(url, lambda route: route.fulfill(status=504, content_type="text/html", body="late"))
    confirm = app.dialog().get_by_role("button", name="Import", exact=True)
    confirm.click()
    expect(app.dialog()).to_contain_text("This is what the file would still change.")
    expect(section(app, "1 group is new")).to_be_visible()

    # Then the server makes the import.
    fleet.api("POST", "/v1/import", {"version": 1, "groups": [{"name": "south"}]})
    app.page.unroute(url)
    app.watch.expect_refusal(url, 409)
    confirm.click()
    expect(app.dialog()).to_contain_text("perhaps by the import that got no answer")
    expect(app.dialog()).not_to_contain_text("nothing was imported")
    expect(app.dialog()).to_contain_text("The project is already as the file says")


@pytest.mark.parametrize("how", ["no-answer", "refused", "gateway"])
def test_a_lost_import_is_still_said_when_comparing_again_fails(app, fleet, how):
    app.sign_in()
    start_an_import_a_proxy_loses(app)
    preview = f"{fleet.url}/api/v1/import/preview"
    if how == "no-answer":
        app.watch.expect_lost(preview)
        app.page.route(preview, lambda route: route.abort())
        says = "No answer came back."
    elif how == "refused":
        app.watch.expect_refusal(preview, 403)
        app.page.route(preview, lambda route: route.fulfill(status=403, json={"error": "your role does not allow this"}))
        says = "your role does not allow this"
    else:
        app.watch.expect_refusal(preview, 502)
        app.page.route(preview, lambda route: route.fulfill(status=502, content_type="text/html", body="<h1>Bad gateway</h1>"))
        says = "only a 502 on the way to it"
    app.dialog().get_by_role("button", name="Import", exact=True).click()

    for _ in range(2):
        expect(app.dialog()).to_contain_text("No answer to the import came back, so it may have been made")
        expect(app.dialog().get_by_role("alert")).to_contain_text(says)
        expect(app.dialog()).not_to_contain_text("can't be imported")
        expect(app.dialog()).not_to_contain_text("Nothing was changed")
        app.dialog().get_by_role("button", name="Compare again").click()
    expect(app.dialog().get_by_role("alert")).to_be_visible()
    app.check("may-have-been-made")

    app.page.unroute(preview)
    app.dialog().get_by_role("button", name="Compare again").click()
    expect(app.dialog()).to_contain_text("The project is already as the file says")
    app.settle()
    assert len(imports(fleet)) == 1


def test_the_dialog_stays_until_the_import_has_its_outcome(app, fleet):
    app.sign_in()
    held = []
    app.page.route("**/api/v1/import?*", lambda route: held.append(route))
    start(app, written(groups=[{"name": "south"}]))
    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.button("Importing…")).to_be_focused()
    expect(app.button("Cancel")).to_be_disabled()
    expect(app.button("Choose another file")).to_be_disabled()
    # A browser may let a page refuse the first of these only.
    for _ in range(3):
        app.page.keyboard.press("Escape")
    expect(app.dialog()).to_be_visible()

    held[0].continue_()
    expect(app.dialog()).to_contain_text("Imported.")
    app.settle()
    app.page.keyboard.press("Escape")
    expect(app.dialog()).to_have_count(0)


def test_every_device_that_leaves_a_group_can_be_read(app, seeded):
    devices = [f"d-{number:02}" for number in range(60)]
    seeded.api("PUT", "/v1/groups/lab/devices", {"devices": devices})
    app.sign_in()
    start(app, written(groups=[{"name": "lab", "devices": []}]))
    lab = section(app, "1 group is new or holds other devices")
    expect(lab).to_contain_text("Removes 60 devices: d-00, d-01, d-02 and 57 more")
    lab.get_by_role("button", name="57 more").press("Enter")
    expect(lab).to_contain_text("d-52 and 7 more")
    lab.get_by_role("button", name="7 more").press("Enter")
    expect(lab).to_contain_text(", ".join(devices))
    expect(lab.get_by_role("button", name="Show fewer")).to_be_focused()
    app.check("every-device")


def test_a_file_of_a_fleet_is_counted_and_a_few_of_it_listed(app, server):
    server.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    app.sign_in()
    sites = ["oslo", "oslo", "bergen"]
    devices = [{"id": f"d-{number}", "fields": {"site": sites[number % 3]}} for number in range(6000)]
    flags = [{"name": f"flag-{number:03}", "settings": {"all_devices": "on"}} for number in range(200)]
    flags[0]["settings"]["devices"] = {f"d-{number}": "off" for number in range(3000)}
    held = hold(app, COUNTS)
    start(app, json.dumps({"version": 1, "flags": flags, "devices": devices}))

    on = section(app, "200 flags are set for more devices")
    expect(on.get_by_role("listitem")).to_have_count(5)
    expect(section(app, "6,000 devices get field values")).to_contain_text("oslo on 4,000 devices")
    expect(section(app, "200 new flags")).to_contain_text("Off for 3,000 devices: d-0, d-1, d-2 and 2,997 more")
    app.check("fleet")
    on.get_by_role("button", name="Show more").click()
    expect(on.get_by_role("listitem")).to_have_count(55)
    expect(on).to_contain_text("55 of 200 shown")
    arrived(app, held)
    held[0].continue_()
    expect(counted(app)).to_have_text("No flag turns on or off for any device.")
    expect(on).to_contain_text("Turns on or off for no device: none declares it")
    expect(on).to_contain_text("55 of 200 shown")

    # The test's server takes a body of a mebibyte. It says so and closes the connection,
    # which the browser may find closed before it has the answer.
    app.watch.expect_refusal(f"{server.url}/api/v1/import/preview", 413)
    app.watch.expect_lost(f"{server.url}/api/v1/import/preview")
    app.dialog().get_by_role("button", name="Choose another file").click()
    pick(app, " " * 1_200_000)
    expect(app.dialog().get_by_role("alert")).to_contain_text("max_body_bytes")


def test_an_export_imports_to_the_same_state_in_another_project(app, fleet, tmp_path):
    app.sign_in()
    fleet.api("POST", "/v1/projects", {"name": "copy"})
    fleet.api("PUT", f"/v1/people/{app.id_of(ADMIN)}/access", {"role": "admin", "groups": None, "own_flags": False}, project="copy")
    app.settle()
    app.page.reload()
    app.listed()

    with app.page.expect_download() as saving:
        app.button("Export").click()
    assert saving.value.suggested_filename == "iof-default.json"
    file = tmp_path / "iof-default.json"
    saving.value.save_as(file)
    # A file of what is there changes nothing there.
    app.button("Import").click()
    app.dialog().get_by_label("Choose a file").set_input_files(file)
    expect(app.dialog()).to_contain_text("The project is already as the file says")
    expect(section(app, "1 flag stays disabled")).to_have_count(0)
    app.confirm("Close")

    app.settle()
    app.open("flags?project=copy")
    app.heading("Flags")
    app.settle()
    app.button("Import").click()
    expect(app.dialog()).to_contain_text("In the project copy")
    app.dialog().get_by_label("Choose a file").set_input_files(file)
    expect(section(app, "5 new flags")).to_be_visible()
    app.dialog().get_by_role("button", name="Import", exact=True).click()
    expect(app.dialog()).to_contain_text("Imported.")
    app.settle()
    app.confirm("Close")
    with app.page.expect_download() as saving:
        app.button("Export").click()
    assert saving.value.suggested_filename == "iof-copy.json"
    copy = tmp_path / "iof-copy.json"
    saving.value.save_as(copy)
    assert copy.read_bytes() == file.read_bytes()


def test_who_is_offered_an_import_and_an_export(app, fleet):
    fleet.api("POST", "/v1/roles", {"name": "blind", "permissions": ["groups.manage"]})
    app.sign_in(VIEWER)
    access = {"role": "viewer", "groups": None, "own_flags": False}
    for offered, change in [
        (["Export"], {}),
        (["Export", "Import"], {"role": "operator"}),
        (["Import"], {"role": "blind"}),
        # An import may change anything, so a limited person makes none.
        (["Export"], {"role": "operator", "own_flags": True}),
        ([], {"role": "operator", "groups": ["lab"]}),
    ]:
        app.limit(VIEWER, {**access, **change})
        app.heading("Flags")
        app.settle()
        for button in ["Export", "Import"]:
            expect(app.button(button)).to_have_count(1 if button in offered else 0)


def test_a_change_the_person_may_not_make_refuses_the_file(app, fleet):
    fleet.api("POST", "/v1/roles", {"name": "blind", "permissions": ["groups.manage"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    app.heading("Flags")
    app.settle()
    app.watch.expect_refusal(f"{fleet.url}/api/v1/import/preview", 403)
    start(app, written(flags=[{"name": "new-ui", "settings": {"all_devices": "on"}}]))
    expect(app.dialog().get_by_role("alert")).to_contain_text("line 7")
    app.settle()
    assert imports(fleet) == []


def test_a_denied_import_says_so_and_can_be_tried_again(app, fleet):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    hook = {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"}
    made = fleet.api("POST", "/v1/decision-hooks", hook)
    app.sign_in()
    with app.page.expect_response("**/api/v1/import/preview") as answer:
        start(app, written(flags=[{"name": "beacon", "settings": {"all_devices": "on"}}]))
    app.watch.expect_refusal(f"{fleet.url}/api/v1/import?expected={answer.value.json()['digest']}", 403)
    confirm = app.dialog().get_by_role("button", name="Import", exact=True)
    confirm.click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("line 7")
    expect(section(app, "1 flag is set for more")).to_contain_text("beacon")
    expect(confirm).to_be_focused()
    app.check("denied")
    assert imports(fleet) == []

    fleet.api("DELETE", f"/v1/decision-hooks/{made['id']}")
    confirm.click()
    expect(app.dialog()).to_contain_text("The change log has the change in one entry.")
    app.settle()
    assert [entry["detail"]["flags"] for entry in imports(fleet)] == [["beacon"]]


def test_a_file_is_imported_with_the_keyboard_alone_and_by_dropping_it(app, fleet):
    app.sign_in()
    keyboard = app.page.keyboard
    app.button("Import").focus()
    keyboard.press("Enter")
    chooser = app.dialog().get_by_label("Choose a file")
    with app.page.expect_file_chooser() as choosing:
        # Read after asking for the chooser, since the page hears of both in that order. A key
        # comes another way, and on a busy page would open the chooser before it is listened for.
        expect(chooser).to_be_focused()
        keyboard.press("Enter")
    text = written(groups=[{"name": "south"}])
    choosing.value.set_files({"name": "fleet.json", "mimeType": "application/json", "buffer": text.encode()})
    # The focus is where the changes start, so neither a screen reader nor Tab loses the place.
    expect(app.dialog().get_by_text("The file makes 1 change,")).to_be_focused()
    confirm = app.dialog().get_by_role("button", name="Import", exact=True)
    for _ in range(5):
        keyboard.press("Tab")
        if confirm.evaluate("button => button === document.activeElement"):
            break
    keyboard.press("Enter")
    expect(app.dialog().get_by_text("Imported.")).to_be_focused()
    app.settle()
    keyboard.press("Escape")
    expect(app.button("Import")).to_be_focused()
    assert [entry["detail"]["changes"] for entry in imports(fleet)] == [[{"action": "create_group", "group": "south"}]]

    app.button("Import").click()
    dropped = app.page.evaluate_handle(
        """text => {
            const held = new DataTransfer();
            held.items.add(new File([text], "north.json"));
            return held;
        }""",
        written(groups=[{"name": "north"}]),
    )
    app.dialog().get_by_text("or drop it here").dispatch_event("drop", {"dataTransfer": dropped})
    expect(app.page.get_by_role("dialog", name="Import north.json")).to_be_visible()
    expect(section(app, "1 group is new")).to_contain_text("north")


def test_an_export_that_fails_says_why(app, seeded):
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "viewer", "groups": None, "own_flags": False})
    app.heading("Flags")
    app.settle()
    # Their access is cut after the page was read.
    seeded.api("PUT", f"/v1/people/{app.id_of(VIEWER)}/access", {"role": "viewer", "groups": ["lab"], "own_flags": False})
    app.watch.expect_refusal(f"{seeded.url}/api/v1/export", 403)
    app.button("Export").click()
    expect(app.page.get_by_role("dialog", name="Not exported").get_by_role("alert")).to_contain_text("limited")
    app.check("not-exported")
    app.confirm("Close")
    expect(app.button("Export")).to_be_focused()
