"""The Device fields page of the web application, under Fleet (design/ui.md, "Pages"). The
project's flag fields are defined in Project settings (test_web_project_settings.py)."""
import pytest
from playwright.sync_api import expect

from people import VIEWER


def sign_in(app, **options):
    app.sign_in(path="device-fields", heading="Device fields", **options)


def row(app, name):
    return app.page.locator("tbody tr").filter(has=app.page.get_by_role("cell", name=name, exact=True))


@pytest.mark.changes("POST /v1/fields", "DELETE /v1/fields/{on}/{name}")
def test_device_fields_are_made_and_deleted(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    expect(app.page.get_by_role("main")).to_contain_text("No device fields yet.")
    app.check("no-fields")

    def create(name, *choices):
        app.button("Create").click()
        dialog.get_by_label("Name").fill(name)
        for choice in choices:
            dialog.get_by_label(choice).check()

    create("site")
    app.confirm("Create")
    expect(row(app, "site")).to_contain_text("siteTextOperatorsNoAny textNo")
    assert app.logged("create_field") == ("Ada Admin", {"on": "device", "name": "site"})

    create("modem", "Version", "The device")
    app.check("create")
    app.confirm("Create")
    expect(row(app, "modem")).to_contain_text("modemVersionThe deviceNoAny textNo")
    assert app.logged("create_field")[1] == {"on": "device", "name": "modem", "version": True, "reported": True}

    create("tier", "Required")
    expect(dialog).to_contain_text("A device with no tier gets it off, in case it is a vip.")
    app.confirm("Create")
    expect(row(app, "tier")).to_contain_text("tierTextOperatorsYesAny text")
    assert app.logged("create_field")[1] == {"on": "device", "name": "tier", "must_be_known": True}

    create("region", "The connector")
    # Either answer is wrong for some fields, so none is picked for one the connector sets.
    expect(dialog.get_by_label("Optional")).not_to_be_checked()
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    dialog.get_by_label("Optional").check()
    app.confirm("Create")
    expect(row(app, "region")).to_contain_text("regionTextThe connectorNoAny text")
    assert app.logged("create_field")[1] == {"on": "device", "name": "region", "connector": True, "must_be_known": False}

    create("plan", "A plugin")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    dialog.get_by_label("Required").check()
    app.confirm("Create")
    expect(row(app, "plan")).to_contain_text("planTextA pluginYesAny text")
    assert app.logged("create_field")[1] == {"on": "device", "name": "plan", "plugin": True, "must_be_known": True}

    # Every field is edited, whoever sets its values.
    for name in ["site", "modem", "region", "plan"]:
        expect(app.button(f"Edit {name}")).to_have_count(1)
    # The page holds the fields of devices alone: a flag's are defined in Project settings.
    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    app.page.reload()
    expect(row(app, "site")).to_have_count(1)
    expect(row(app, "ticket")).to_have_count(0)

    app.button("Create").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields", 409)
    dialog.get_by_label("Name").fill("site")
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already exists")
    dialog.get_by_role("button", name="Cancel").click()
    app.check("fields")

    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo"}})
    app.button("Delete site").click()
    expect(dialog).to_contain_text("Deletes the device field and its value on every device that has one.")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("delete")
    app.confirm("Delete")
    expect(row(app, "site")).to_have_count(0)
    assert app.logged("delete_field") == ("Ada Admin", {"on": "device", "name": "site", "values_removed": 1})


def test_a_field_that_defines_a_group_is_kept(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("POST", "/v1/groups", {"name": "north"})
    seeded.api("PUT", "/v1/groups/north/match", {"match": {"site": "oslo"}})
    sign_in(app)

    app.button("Delete site").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/site", 409)
    app.dialog().get_by_role("button", name="Delete").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("north")
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(row(app, "site")).to_have_count(1)


def test_only_a_project_admin_is_offered_changes(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    sign_in(app, person=VIEWER)
    for level in [None, "member"]:
        if level:
            app.give(VIEWER, level)
        expect(row(app, "site")).to_have_count(1)
        app.settle()
        for change in ["Create", "Delete site", "Edit site"]:
            expect(app.button(change)).to_have_count(0)
    app.check("viewer")

    app.give(VIEWER, "project_admin")
    expect(row(app, "site")).to_have_count(1)
    expect(app.button("Create")).to_be_visible()


@pytest.mark.changes("POST /v1/fields", "PATCH /v1/fields/{on}/{name}")
def test_a_field_the_connector_sets_is_made_to_make_groups(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "region", "connector": True, "must_be_known": False})
    sign_in(app)
    dialog = app.dialog()
    expect(row(app, "region")).to_contain_text("regionTextThe connectorNoAny textNo")

    app.button("Edit region").click()
    expect(dialog.get_by_role("heading", name="Edit region")).to_be_visible()
    dialog.get_by_label("One for each value").check()
    expect(dialog).to_contain_text("IoF makes a group, such as region=oslo, when a device first checks in with the value.")
    dialog.get_by_label("Most groups (optional)").fill("0")
    expect(dialog).to_contain_text("Give a whole number from 1")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Most groups (optional)").fill("25")
    app.check("make-groups")
    app.confirm("Save")
    expect(row(app, "region")).to_contain_text("One for each value, up to 25")
    plain = {"on": "device", "name": "region", "connector": True, "must_be_known": False}
    assert edits(app) == ("region", plain, {**plain, "makes_groups": True, "max_groups": 25})

    app.button("Edit region").click()
    dialog.get_by_label("None", exact=True).check()
    expect(dialog).to_contain_text("The field stops making groups. Those it made stay, as ordinary groups.")
    app.confirm("Save")
    expect(row(app, "region")).to_contain_text("The connectorNoAny textNo")
    assert edits(app)[2] == plain

    # Only a field the connector sets makes groups.
    app.button("Create").click()
    dialog.get_by_label("Name").fill("site")
    expect(dialog.get_by_label("One for each value")).to_have_count(0)
    dialog.get_by_label("The connector").check()
    dialog.get_by_label("Optional").check()
    dialog.get_by_label("One for each value").check()
    app.confirm("Create")
    expect(row(app, "site")).to_contain_text("One for each value")
    assert app.logged("create_field")[1] == {
        "on": "device",
        "name": "site",
        "connector": True,
        "must_be_known": False,
        "makes_groups": True,
    }


def edits(app):
    """The field last edited, and its definition before and after."""
    by, detail = app.logged("edit_field")
    assert by == "Ada Admin"
    return detail["name"], detail["before"], detail["after"]


def add_choices(dialog, *choices):
    """Adds each of `choices` to the open dialog's list, one at a time."""
    for choice in choices:
        dialog.get_by_label("Value to add").fill(choice)
        dialog.get_by_role("button", name="Add value").click()


def listed_choices(dialog):
    return dialog.get_by_role("list", name="Allowed values").get_by_role("listitem")


@pytest.mark.changes("PATCH /v1/fields/{on}/{name}")
def test_a_field_is_given_choices_changed_and_left_to_take_any_text(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier"})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "channel", "reported": True})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"tier": "gold"}})
    sign_in(app)
    dialog = app.dialog()
    expect(row(app, "tier")).to_contain_text("Any text")
    # IoF does not choose what a device reports.
    app.button("Edit channel").click()
    expect(dialog.get_by_label("Value to add")).to_have_count(0)
    dialog.get_by_role("button", name="Cancel").click()

    # Each choice is an entry of its own, added once, and one can be taken out again.
    app.button("Edit tier").click()
    add_choices(dialog, "standard", "vip", "basic")
    dialog.get_by_label("Value to add").fill("vip")
    expect(dialog.get_by_role("button", name="Add value")).to_be_disabled()
    dialog.get_by_label("Value to add").fill("")
    dialog.get_by_role("button", name="Remove basic").click()
    expect(listed_choices(dialog)).to_have_text(["standard", "vip"])
    app.check("choices")

    # A list that leaves out a value a device has is refused, naming it.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/tier", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text('"gold"')
    app.check("choices-refused")
    dialog.get_by_role("button", name="Cancel").click()

    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"tier": "vip"}})
    app.button("Edit tier").click()
    add_choices(dialog, "standard", "vip")
    app.confirm("Save")
    expect(row(app, "tier").locator("code")).to_have_text(["standard", "vip"])
    assert edits(app)[2]["choices"] == ["standard", "vip"]
    app.check("fields-with-choices")

    app.button("Edit tier").click()
    expect(listed_choices(dialog)).to_have_text(["standard", "vip"])
    dialog.get_by_role("button", name="Remove standard").click()
    dialog.get_by_role("button", name="Remove vip").click()
    expect(dialog).to_contain_text("With none listed, any text is allowed.")
    app.check("choices-off")
    app.confirm("Save")
    expect(row(app, "tier")).to_contain_text("Any text")
    assert edits(app)[1]["choices"] == ["standard", "vip"]
    assert "choices" not in edits(app)[2]


@pytest.mark.changes("PATCH /v1/fields/{on}/{name}")
def test_an_edit_from_a_field_someone_else_has_changed_is_warned_of_and_refused(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier"})
    sign_in(app)
    dialog = app.dialog()
    app.button("Edit tier").click()
    add_choices(dialog, "standard", "vip")

    # Someone else gives it choices while the dialog is open, and the page reads them.
    seeded.api("PATCH", "/v1/fields/device/tier", {"choices": ["gold"]})
    with app.page.expect_response(lambda answer: answer.url.endswith("/api/v1/fields")):
        app.page.evaluate("document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))")
    expect(dialog.get_by_role("status")).to_contain_text("This has changed since you opened it.")

    # Saving anyway puts back nothing of theirs.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/tier", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text("changed since it was read")
    assert seeded.api("GET", "/v1/fields")["choices"]["device"]["tier"] == ["gold"]

    # Opened again, it starts from their change, and saves.
    dialog.get_by_role("button", name="Cancel").click()
    app.button("Edit tier").click()
    expect(listed_choices(dialog)).to_have_text(["gold"])
    add_choices(dialog, "silver")
    app.confirm("Save")
    assert seeded.api("GET", "/v1/fields")["choices"]["device"]["tier"] == ["gold", "silver"]


@pytest.mark.changes("POST /v1/fields")
def test_a_field_is_made_with_choices_and_one_the_device_reports_takes_none(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    app.button("Create").click()
    expect(dialog.get_by_role("heading", name="Create device field")).to_be_visible()
    dialog.get_by_label("Name").fill("zone")
    # Enter adds the typed choice too.
    dialog.get_by_label("Value to add").fill("north")
    dialog.get_by_label("Value to add").press("Enter")
    add_choices(dialog, "south")
    expect(listed_choices(dialog)).to_have_text(["north", "south"])
    app.check("create-with-choices")
    app.confirm("Create")
    expect(row(app, "zone").locator("code")).to_have_text(["north", "south"])
    assert app.logged("create_field")[1] == {"on": "device", "name": "zone", "choices": ["north", "south"]}

    # IoF does not choose what a device reports, so such a field is offered no choices.
    app.button("Create").click()
    dialog.get_by_label("Name").fill("channel")
    dialog.get_by_label("The device").check()
    expect(dialog.get_by_label("Value to add")).to_have_count(0)
    dialog.get_by_role("button", name="Cancel").click()


@pytest.mark.changes("PATCH /v1/fields/{on}/{name}")
def test_a_field_is_renamed_and_given_another_type_and_source(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier", "choices": ["gold", "vip"]})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"tier": "gold"}})
    seeded.api("POST", "/v1/groups", {"name": "best"})
    seeded.api("PUT", "/v1/groups/best/match", {"match": {"tier": "gold"}})
    sign_in(app)
    dialog = app.dialog()

    # A name another field has is refused.
    app.button("Edit tier").click()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Name").fill("site")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/tier", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text("site")

    dialog.get_by_label("Name").fill("plan")
    expect(dialog).to_contain_text("Devices keep their values, and conditions use the new name.")
    dialog.get_by_label("Version").check()
    dialog.get_by_label("The connector").check()
    expect(dialog).to_contain_text("Devices keep the values they have until the connector gives new ones.")
    expect(dialog).to_contain_text("The connector must send plan instead of tier, or devices lose the value.")
    expect(dialog).to_contain_text("The list of allowed values is removed")
    # Either answer is wrong for some fields, so none is picked for one the connector comes to set.
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Optional").check()
    app.check("edit-every-part")
    app.confirm("Save")
    expect(row(app, "plan")).to_contain_text("planVersionThe connectorNoAny textNo")
    expect(row(app, "tier")).to_have_count(0)
    name, before, after = edits(app)
    assert (name, before["choices"], after["name"], after["connector"], after["version"]) == ("tier", ["gold", "vip"], "plan", True, True)

    device = seeded.api("GET", "/v1/devices/sensor-1")
    assert device["fields"] == {"plan": "gold"}
    assert device["field_sources"]["plan"]["given_by"] == "operator"
    app.page.goto(f"{app.server.url}/devices/sensor-1")
    expect(app.page.get_by_role("main")).to_contain_text("An operator")
    app.check("a-value-from-the-source-before")

    # The version mark stays while a group compares versions of the field.
    seeded.api("POST", "/v1/groups", {"name": "newer"})
    seeded.api("PUT", "/v1/groups/newer/match", {"conditions": ["plan>=2.0.0"]})
    app.page.goto(f"{app.server.url}/device-fields")
    app.button("Edit plan").click()
    dialog.get_by_label("Text", exact=True).check()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/plan", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text("newer")
    dialog.get_by_role("button", name="Cancel").click()

    app.page.goto(f"{app.server.url}/history")
    expect(app.page.get_by_role("main")).to_contain_text("plan")
    app.check("history")


@pytest.mark.changes("PATCH /v1/fields/{on}/{name}", "POST /v1/fields/{on}/{name}/preview")
def test_the_devices_a_required_field_changes_are_counted_before_it_is_saved(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier"})
    seeded.api("POST", "/v1/groups", {"name": "vips"})
    seeded.api("PUT", "/v1/groups/vips/match", {"match": {"tier": "vip"}})
    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    seeded.api("PUT", "/v1/flags/new-ui/settings/groups/vips", {"value": "off"})
    sign_in(app)
    dialog = app.dialog()

    app.button("Edit tier").click()
    dialog.get_by_label("Required").check()
    counted = dialog.get_by_role("status")
    expect(counted).to_contain_text("with no value:")
    expect(counted).to_contain_text("new-ui turns off for")
    app.check("required-counted")
    app.confirm("Save")
    expect(row(app, "tier")).to_contain_text("tierTextOperatorsYes")

    app.button("Edit tier").click()
    dialog.get_by_label("Optional").check()
    expect(counted).to_contain_text("new-ui turns on for")
    expect(counted).to_contain_text("The project's decision hooks, if any, are asked about each flag first.")
    app.check("optional-counted")
    app.confirm("Save")
    expect(row(app, "tier")).to_contain_text("tierTextOperatorsNo")
