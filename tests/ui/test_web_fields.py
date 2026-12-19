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
    expect(row(app, "site")).to_contain_text("siteOperatorsNoneAny textNo")
    assert app.logged("create_field") == ("Ada Admin", {"on": "device", "name": "site"})

    create("modem", "A version", "The device")
    app.check("create")
    app.confirm("Create")
    expect(row(app, "modem")).to_contain_text("modemThe deviceVersionNone: devices report its valuesNo")
    assert app.logged("create_field")[1] == {"on": "device", "name": "modem", "version": True, "reported": True}

    create("tier", "Also gets off what those groups turn off: the field must be known")
    app.confirm("Create")
    expect(row(app, "tier")).to_contain_text("tierOperatorsMust be known")
    assert app.logged("create_field")[1] == {"on": "device", "name": "tier", "must_be_known": True}

    create("region", "The connector, at each check-in")
    # Either answer is wrong for some fields, so none is picked for one the connector sets.
    expect(dialog.get_by_label("Is left out of the field's groups")).not_to_be_checked()
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    dialog.get_by_label("Is left out of the field's groups").check()
    app.confirm("Create")
    expect(row(app, "region")).to_contain_text("regionThe connectorNone")
    assert app.logged("create_field")[1] == {"on": "device", "name": "region", "connector": True, "must_be_known": False}

    create("plan", "The project's field source, a plugin, at each check-in")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    dialog.get_by_label("Also gets off what those groups turn off").check()
    app.confirm("Create")
    expect(row(app, "plan")).to_contain_text("planA pluginMust be known")
    assert app.logged("create_field")[1] == {"on": "device", "name": "plan", "plugin": True, "must_be_known": True}

    # A device-reported field is only deleted; one the connector sets is edited for its groups.
    expect(app.button("Edit modem")).to_have_count(0)
    expect(app.button("Delete modem")).to_have_count(1)
    expect(app.button("Edit region")).to_have_count(1)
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


def test_only_an_unlimited_admin_is_offered_changes(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    sign_in(app, person=VIEWER)
    for access in [None, {"role": "admin", "groups": None, "own_flags": True}]:
        if access:
            app.limit(VIEWER, access)
        expect(row(app, "site")).to_have_count(1)
        app.settle()
        for change in ["Create", "Delete site", "Edit site"]:
            expect(app.button(change)).to_have_count(0)
    app.check("viewer")

    # The server tells the fields to nobody limited to groups, so the rail does not lead here.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields", 403)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    expect(app.page.get_by_role("alert")).to_be_visible()
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("Device fields")).to_have_count(0)


@pytest.mark.changes("POST /v1/fields", "PUT /v1/fields/{on}/{name}/makes-groups")
def test_a_field_the_connector_sets_is_made_to_make_groups(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "region", "connector": True, "must_be_known": False})
    sign_in(app)
    dialog = app.dialog()
    expect(row(app, "region")).to_contain_text("regionThe connectorNoneNone: the connector sets its valuesNo")

    app.button("Edit region").click()
    expect(dialog.get_by_role("heading", name="Edit region")).to_be_visible()
    dialog.get_by_label("Makes one for each value, such as region=oslo, as devices check in").check()
    dialog.get_by_label("Most groups it makes").fill("0")
    expect(dialog).to_contain_text("Give a whole number from 1")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Most groups it makes").fill("25")
    app.check("make-groups")
    app.confirm("Save")
    expect(row(app, "region")).to_contain_text("One for each value, up to 25")
    assert app.logged("set_field_groups") == ("Ada Admin", {"name": "region", "makes_groups": True, "max_groups": 25})

    app.button("Edit region").click()
    dialog.get_by_label("Makes none").check()
    expect(dialog).to_contain_text("The groups the field made stay")
    app.confirm("Save")
    expect(row(app, "region")).to_contain_text("The connectorNoneNone: the connector sets its valuesNo")
    assert app.logged("set_field_groups")[1] == {"name": "region", "makes_groups": False}

    # Only a field the connector sets makes groups.
    app.button("Create").click()
    dialog.get_by_label("Name").fill("site")
    expect(dialog.get_by_label("Makes none")).to_have_count(0)
    dialog.get_by_label("The connector, at each check-in").check()
    dialog.get_by_label("Is left out of the field's groups").check()
    dialog.get_by_label("Makes one for each value, such as site=oslo, as devices check in").check()
    app.confirm("Create")
    expect(row(app, "site")).to_contain_text("One for each value")
    assert app.logged("create_field")[1] == {
        "on": "device",
        "name": "site",
        "connector": True,
        "must_be_known": False,
        "makes_groups": True,
    }


def add_choices(dialog, *choices):
    """Adds each of `choices` to the open dialog's list, one at a time."""
    for choice in choices:
        dialog.get_by_label("Choice to add").fill(choice)
        dialog.get_by_role("button", name="Add choice").click()


def listed_choices(dialog):
    return dialog.get_by_role("list", name="Choices").get_by_role("listitem")


@pytest.mark.changes("PUT /v1/fields/{on}/{name}/choices")
def test_a_field_is_given_choices_changed_and_left_to_take_any_text(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier"})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "channel", "reported": True})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"tier": "gold"}})
    sign_in(app)
    dialog = app.dialog()
    expect(row(app, "tier")).to_contain_text("Any text")
    # IoF does not choose what a device reports.
    expect(row(app, "channel")).to_contain_text("None: devices report its values")
    expect(app.button("Edit channel")).to_have_count(0)

    # Each choice is an entry of its own, added once, and one can be taken out again.
    app.button("Edit tier").click()
    add_choices(dialog, "standard", "vip", "basic")
    dialog.get_by_label("Choice to add").fill("vip")
    expect(dialog.get_by_role("button", name="Add choice")).to_be_disabled()
    dialog.get_by_label("Choice to add").fill("")
    dialog.get_by_role("button", name="Remove basic").click()
    expect(listed_choices(dialog)).to_have_text(["standard", "vip"])
    app.check("choices")

    # A list that leaves out a value a device has is refused, naming it.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/device/tier/choices", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text('"gold"')
    app.check("choices-refused")
    dialog.get_by_role("button", name="Cancel").click()

    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"tier": "vip"}})
    app.button("Edit tier").click()
    add_choices(dialog, "standard", "vip")
    app.confirm("Save")
    expect(row(app, "tier").locator("code")).to_have_text(["standard", "vip"])
    assert app.logged("set_field_choices") == ("Ada Admin", {"on": "device", "name": "tier", "choices": ["standard", "vip"]})
    app.check("fields-with-choices")

    app.button("Edit tier").click()
    expect(listed_choices(dialog)).to_have_text(["standard", "vip"])
    dialog.get_by_role("button", name="Remove standard").click()
    dialog.get_by_role("button", name="Remove vip").click()
    expect(dialog).to_contain_text("The field takes any text.")
    app.check("choices-off")
    app.confirm("Save")
    expect(row(app, "tier")).to_contain_text("Any text")
    assert app.logged("set_field_choices")[1] == {"on": "device", "name": "tier", "choices": []}


@pytest.mark.changes("POST /v1/fields")
def test_a_field_is_made_with_choices_and_one_the_device_reports_takes_none(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    app.button("Create").click()
    expect(dialog.get_by_role("heading", name="Create device field")).to_be_visible()
    dialog.get_by_label("Name").fill("zone")
    # Enter adds the typed choice too.
    dialog.get_by_label("Choice to add").fill("north")
    dialog.get_by_label("Choice to add").press("Enter")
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
    expect(dialog.get_by_label("Choice to add")).to_have_count(0)
    expect(dialog).to_contain_text("A field the device reports takes no choices")
    dialog.get_by_role("button", name="Cancel").click()
