"""The groups page and a group's page of the web application (design/ui.md, "Pages")."""
import pathlib

import pytest
from playwright.sync_api import expect

from people import EDITOR, VIEWER


def sign_in(app, **options):
    app.sign_in(path="groups", heading="Groups", **options)


def open_group(app, name):
    app.page.get_by_role("link", name=name, exact=True).click()
    app.heading(name)
    app.settle()


@pytest.fixture
def sited(seeded):
    """Two sites, a device at each, with a modem of a version; and an empty group."""
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "modem", "version": True})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo", "modem": "2.0.0-rc.1"}})
    seeded.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "bergen", "modem": "2.0.0"}})
    seeded.api("POST", "/v1/groups", {"name": "north"})
    return seeded


def test_the_list_is_searched_sorted_and_paged(app, sited):
    sited.api("PUT", "/v1/groups/north/match", {"conditions": ["site=oslo", "modem>=2.0.0"], "any": True})
    sign_in(app)
    expect(app.names()).to_have_text(["lab", "north"])
    expect(app.row("lab")).to_contain_text("1None: lists sensor-1")
    expect(app.row("north")).to_contain_text("2site is oslo or modem is at least 2.0.0")
    expect(app.shown()).to_have_text("2 of 2 groups")
    expect(app.page.get_by_role("main")).to_contain_text("Sets of devices, chosen by hand or matched by their fields")
    app.check("groups")

    app.page.get_by_label("Search").fill("nor")
    expect(app.names()).to_have_text(["north"])
    app.page.get_by_label("Search").fill("south")
    expect(app.page.get_by_role("main")).to_contain_text("No groups match.")
    app.page.get_by_label("Search").fill("")
    app.button("Group").click()
    expect(app.names()).to_have_text(["north", "lab"])
    app.button("Created").click()
    expect(app.names()).to_have_text(["lab", "north"])

    for number in range(58):
        sited.api("POST", "/v1/groups", {"name": f"site-{number:02}"})
    app.settle()
    app.page.reload()
    expect(app.shown()).to_have_text("50 of 60 groups")
    app.button("Next").click()
    expect(app.names()).to_have_count(10)


def test_signing_in_returns_to_a_groups_page(app, sited):
    # It is empty, so the page has no list.
    app.sign_in(path="groups/north", heading="north")

    expect(app.page.get_by_role("main")).to_contain_text("It lists no devices and has no conditions.")


def members(app):
    return app.page.get_by_role("table", name="Devices").locator("tbody tr")


@pytest.mark.changes("POST /v1/groups", "PATCH /v1/groups/{group}/devices")
def test_a_group_is_made_and_given_devices(app, seeded, tmp_path):
    sign_in(app)

    app.button("Create").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/groups", 409)
    app.dialog().get_by_label("Name").fill("lab")
    app.dialog().get_by_role("button", name="Create").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("already exists")
    app.check("create-refused")
    app.dialog().get_by_label("Name").fill("field")
    app.confirm("Create")

    # It opens, empty, so that it can be given devices next.
    app.heading("field")
    assert app.logged("create_group")[0] == "Ada Admin"
    assert app.logged("create_group")[1]["name"] == "field"
    expect(app.page.get_by_role("main")).to_contain_text("It lists no devices and has no conditions.")
    expect(app.button("Export IDs")).to_have_count(0)
    app.check("new-group")

    app.button("Add devices").click()
    dialog = app.dialog()
    expect(dialog).to_have_accessible_name("Add devices to the field group")
    dialog.get_by_label("Device IDs").fill("sensor-2\nnot-yet-here\n\nsensor-2\n")
    expect(dialog).to_contain_text("Read 2 IDs: 0 already in the group.")
    expect(dialog).to_contain_text("This adds 2 devices.")
    app.check("add-devices")
    app.confirm("Add")

    holds = app.page.get_by_role("region", name="Holds")
    expect(holds).to_contain_text("2 devices")
    # One list of every device, and one that has not checked in says so.
    expect(members(app)).to_have_count(2)
    expect(app.row("not-yet-here")).to_contain_text("Not checked in")
    expect(app.row("not-yet-here")).to_contain_text("Never")
    expect(app.row("sensor-2").get_by_role("link", name="sensor-2")).to_be_visible()
    assert app.logged("add_group_devices") == ("Ada Admin", {"group": "field", "devices": ["sensor-2", "not-yet-here"]})
    app.check("group")

    # From a CSV, by the column of IDs: what is new, what is there, what is refused, and what
    # has a space, which is added but warned of.
    table = tmp_path / "fleet.csv"
    table.write_text("site,serial\noslo,sensor-1\nbergen,sensor-2\noslo,bad id\noslo,bell\x07\n")
    app.button("Add devices").click()
    dialog.locator("input[type=file]").set_input_files(table)
    file = dialog.get_by_role("group", name="File")
    expect(file).to_contain_text("fleet.csv")
    expect(dialog.get_by_label("Column", exact=True)).to_have_value("1")
    expect(file.get_by_label("The first row names the columns")).to_be_checked()
    expect(dialog).to_contain_text("Read 4 IDs: 1 already in the group, 1 refused.")
    expect(dialog).to_contain_text('"bad id"')
    expect(dialog).to_contain_text("This adds 2 devices.")
    app.check("add-from-file")
    # The other column, whose first row is no heading of IDs.
    dialog.get_by_label("Column", exact=True).select_option("0")
    expect(file.get_by_label("The first row names the columns")).not_to_be_checked()
    dialog.get_by_label("Column", exact=True).select_option("1")
    file.get_by_label("The first row names the columns").check()
    app.confirm("Add")
    expect(holds).to_contain_text("4 devices")
    assert app.logged("add_group_devices") == ("Ada Admin", {"group": "field", "devices": ["sensor-1", "bad id"]})

    # A text file, one ID a line under a heading, with typed IDs beside it.
    lines = tmp_path / "ids.txt"
    lines.write_text("serial\nsensor-1\nspare-1\n")
    app.button("Add devices").click()
    dialog.locator("input[type=file]").set_input_files(lines)
    dialog.get_by_label("Device IDs").fill("spare-2")
    heading = file.get_by_label("The first line is a heading")
    expect(heading).to_be_checked()
    expect(dialog.get_by_label("Column", exact=True)).to_have_count(0)
    expect(dialog).to_contain_text("Read 3 IDs: 1 already in the group.")
    heading.uncheck()
    expect(dialog).to_contain_text("Read 4 IDs: 1 already in the group.")
    file.get_by_role("button", name="Remove").click()
    expect(dialog).to_contain_text("Read 1 ID: 0 already in the group.")
    app.confirm("Add")
    assert app.logged("add_group_devices") == ("Ada Admin", {"group": "field", "devices": ["spare-2"]})

    with app.page.expect_download() as saved:
        app.button("Export IDs").click()
    assert saved.value.suggested_filename == "field-devices.txt"
    expected = "bad id\nnot-yet-here\nsensor-1\nsensor-2\nspare-2\n"
    assert pathlib.Path(saved.value.path()).read_text() == expected

    # Several leave at once, named in the confirmation, which says what they lose.
    seeded.api("PUT", "/v1/flags/new-ui/settings/groups/field", {"value": "on"})
    app.page.get_by_label("Choose not-yet-here").check()
    app.page.get_by_label("Choose sensor-1").check()
    expect(app.page.get_by_role("search")).to_contain_text("2 chosen")
    app.button("Remove").click()
    expect(dialog).to_have_accessible_name("Remove 2 devices from field")
    expect(dialog.get_by_role("list", name="Devices to remove").get_by_role("listitem")).to_have_text(["not-yet-here", "sensor-1"])
    expect(dialog.get_by_role("list", name="Settings lost").get_by_role("listitem")).to_have_text(["new-ui on"])
    expect(dialog).to_contain_text("the setting for all devices then decide those flags")
    app.check("remove-devices")
    app.confirm("Remove")
    expect(holds).to_contain_text("3 devices")
    expect(members(app)).to_have_count(3)
    assert app.logged("remove_group_devices") == ("Ada Admin", {"group": "field", "devices": ["not-yet-here", "sensor-1"]})
    expect(app.page.get_by_role("heading", level=1)).to_be_focused()

    # A group larger than a page is chosen whole, not a page at a time.
    many = [f"unit-{number:02}" for number in range(60)]
    seeded.api("PATCH", "/v1/groups/field/devices", {"add": many})
    app.settle()
    app.page.reload()
    expect(holds).to_contain_text("63 devices")
    app.page.get_by_label("Choose every device on this page").check()
    expect(app.page.get_by_role("search")).to_contain_text("50 chosen")
    app.button("Choose all 63 devices").click()
    expect(app.page.get_by_role("search")).to_contain_text("63 chosen")
    app.check("all-chosen")
    app.button("Remove").click()
    expect(dialog).to_have_accessible_name("Remove 63 devices from field")
    app.confirm("Remove")
    expect(holds).to_contain_text("It lists no devices and has no conditions.")
    by, detail = app.logged("remove_group_devices")
    assert (by, detail["group"], sorted(detail["devices"])) == ("Ada Admin", "field", sorted(["bad id", "sensor-2", "spare-2", *many]))
    # A group that lists devices is not defined by fields too, but an empty one may be.
    expect(app.button("Set conditions")).to_be_visible()


@pytest.mark.changes("PUT /v1/groups/{group}/match")
def test_a_group_is_defined_by_each_condition(app, sited):
    sign_in(app)
    open_group(app, "north")
    holds = app.page.get_by_role("region", name="Holds")
    dialog = app.dialog()
    rows = dialog.get_by_role("group")

    def fill(row, field, test, value, highest=None):
        row.get_by_label("Field").select_option(field)
        row.get_by_label("Test").select_option(test)
        row.get_by_label("Lowest" if highest else "Value").fill(value)
        if highest:
            row.get_by_label("Highest").fill(highest)

    both, first, second = ["sensor-1", "sensor-2"], ["sensor-1"], ["sensor-2"]
    for condition, says, members in [
        (("site", "equals", "oslo"), "site is oslo", first),
        (("site", "not_equals", "oslo"), "site is not oslo", second),
        (("site", "in", "oslo, bergen"), "site is one of oslo, bergen", both),
        (("site", "not_in", "bergen, tromso"), "site is none of bergen, tromso", first),
        (("site", "starts_with", "osl"), "site starts with osl", first),
        # A prefix is text, case included: o_ is no pattern, and Osl takes in no oslo.
        (("site", "starts_with", "o_, Osl, bergen"), "site starts with one of o_, Osl, bergen", second),
        (("modem", "at_least", "2.0.0"), "modem is at least 2.0.0", second),
        (("modem", "below", "2.0.0"), "modem is below 2.0.0", first),
        (("modem", "range", "1.0.0", "2.0.0"), "modem is from 1.0.0 to 2.0.0", both),
        (("firmware.version", "at_least", "1.4.0"), "firmware is at least 1.4.0", both),
    ]:
        app.button("Set conditions").click()
        fill(rows.first, *condition)
        app.confirm("Save")
        expect(holds).to_contain_text(f"Every device whose {says}")
        expect(app.names()).to_have_text(members)
        app.shot(f"condition-{condition[0]}-{condition[1]}")
    by, detail = app.logged("set_group_match")
    assert (by, detail["group"]) == ("Ada Admin", "north")
    # A group defined by fields does not list devices too, nor take any off its list.
    expect(app.button("Add devices")).to_have_count(0)
    expect(app.page.get_by_label("Choose sensor-1")).to_have_count(0)

    app.button("Set conditions").click()
    fill(rows.first, "site", "equals", "oslo")
    app.button("Add condition").click()
    fill(rows.nth(1), "modem", "at_least", "2.0.0")
    dialog.get_by_label("Combine").select_option("any")
    app.check("set-conditions")
    app.confirm("Save")
    expect(holds).to_contain_text("Every device that meets any of these:")
    expect(app.names()).to_have_text(both)
    app.check("any-of")

    # It starts with what is there, and a refusal keeps what was typed.
    app.button("Set conditions").click()
    expect(rows).to_have_count(2)
    expect(dialog.get_by_label("Combine")).to_have_value("any")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/groups/north/match", 400)
    rows.nth(1).get_by_label("Value").fill("newest")
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_have_text('"newest" is not a version')
    app.button("Remove condition 2").click()
    app.button("Remove condition 1").click()
    expect(dialog).to_contain_text("the group holds no devices")
    app.confirm("Save")
    expect(holds).to_contain_text("It lists no devices and has no conditions.")


@pytest.mark.changes("PUT /v1/groups/{group}/match")
def test_a_condition_on_a_field_with_choices_picks_from_them(app, sited):
    sited.api("POST", "/v1/fields", {"on": "device", "name": "tier", "choices": ["gold", "silver", "basic", "Oslo, NO"]})
    sited.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo", "tier": "gold"}})
    sign_in(app)
    open_group(app, "north")
    holds, dialog = app.page.get_by_role("region", name="Holds"), app.dialog()
    row = dialog.get_by_role("group", name="Condition 1")
    app.button("Set conditions").click()
    # A field that takes any text has a box, and one with choices a list of them.
    row.get_by_label("Field").select_option("site")
    row.get_by_label("Value").fill("oslo")
    row.get_by_label("Field").select_option("tier")
    expect(row.get_by_label("Value")).to_have_value("")
    expect(row.get_by_label("Value").get_by_role("option")).to_have_text(["Choose a value", "gold", "silver", "basic", "Oslo, NO"])
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    row.get_by_label("Value").select_option("gold")
    app.check("condition-choice")
    app.confirm("Save")
    expect(holds).to_contain_text("Every device whose tier is gold")
    expect(app.names()).to_have_text(["sensor-1"])

    # Several, for a test against a list, starting with the one picked.
    app.button("Set conditions").click()
    # One with a comma is no value of a list, which the commas would split.
    row.get_by_label("Value").select_option("Oslo, NO")
    row.get_by_label("Test").select_option("in")
    expect(row.get_by_role("checkbox")).to_have_count(4)
    expect(row.get_by_label("Oslo, NO")).to_be_disabled()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    row.get_by_label("Test").select_option("equals")
    row.get_by_label("Value").select_option("gold")
    expect(row.get_by_label("Value")).to_have_value("gold")
    row.get_by_label("Test").select_option("in")
    expect(row.get_by_label("gold")).to_be_checked()
    row.get_by_label("basic").check()
    app.check("condition-choices")
    app.confirm("Save")
    expect(holds).to_contain_text("Every device whose tier is one of gold, basic")

    # A prefix is typed.
    app.button("Set conditions").click()
    row.get_by_label("Test").select_option("starts_with")
    expect(row.get_by_label("Values")).to_have_attribute("placeholder", "1FT, 1FM")


def test_no_groups_and_a_viewer(app, server):
    sign_in(app, person=VIEWER)
    expect(app.page.get_by_role("main")).to_contain_text("No groups yet.")
    expect(app.button("Create")).to_have_count(0)
    app.check("no-groups")

    server.api("POST", "/v1/groups", {"name": "lab"})
    app.open("groups/lab")
    app.heading("lab")
    expect(app.page.get_by_role("main")).to_contain_text("0 devices")
    for change in ["Add devices", "Set conditions", "Export IDs"]:
        expect(app.button(change)).to_have_count(0)


def test_an_editor_sees_every_group_and_changes_none(app, sited):
    app.sign_in(EDITOR)
    app.open("groups")
    app.listed("Groups")
    expect(app.names()).to_have_text(["lab", "north"])
    # Groups decide who every flag reaches, so they are a project admin's.
    expect(app.button("Create")).to_have_count(0)

    open_group(app, "lab")
    expect(app.names()).to_have_text(["sensor-1"])
    expect(app.button("Add devices")).to_have_count(0)
    expect(app.page.get_by_label("Choose sensor-1")).to_have_count(0)
    # What they may read they may save.
    expect(app.button("Export IDs")).to_be_visible()
    app.check("editor-group")


@pytest.mark.changes("DELETE /v1/groups/{group}")
def test_a_group_a_field_made_shows_it_and_is_deleted(app, seeded):
    seeded.api(
        "POST",
        "/v1/fields",
        {"on": "device", "name": "site", "connector": True, "must_be_known": False, "makes_groups": True},
    )
    seeded.check_in("sensor-2", ["new-ui"], {}, connector_fields={"site": "oslo"})
    sign_in(app)
    dialog = app.dialog()

    # A flag's setting holds a group.
    open_group(app, "lab")
    app.button("Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("new-ui has a setting for the group")
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()
    dialog.get_by_role("button", name="Cancel").click()

    app.page.goto(f"{app.server.url}/groups")
    app.heading("Groups")
    open_group(app, "site=oslo")
    holds = app.page.get_by_role("region", name="Holds")
    expect(holds).to_contain_text("IoF made it from the field site, so its condition can't change.")
    expect(app.button("Set conditions")).to_have_count(0)
    app.check("made")

    app.button("Delete").click()
    expect(dialog).to_contain_text("The field site made it, so a device that checks in with its value makes it again.")
    app.confirm("Delete")
    app.heading("Groups")
    expect(app.names()).to_have_text(["lab"])
    assert app.logged("delete_group") == ("Ada Admin", {"group": "site=oslo"})
