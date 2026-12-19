"""Flag templates in the web application (design/templates.md, IOF-362): the page that manages
them, the new-flag form that offers them and the limits a new flag is given (IOF-368, IOF-369,
IOF-373), a change that only turns flags off applied to the open flags made from a template
(IOF-392), and a flag's page, which names the template it came from."""
import pytest
from playwright.sync_api import expect

from people import VIEWER


def sign_in(app, **options):
    app.sign_in(path="flag-templates", heading="Flag templates", **options)


def row(app, name):
    return app.page.locator("tbody tr").filter(has=app.page.get_by_text(name, exact=True))


def detail(app, action):
    """The latest entry of `action` in the change log, as the person's."""
    by, logged = app.logged(action)
    assert by == "Ada Admin"
    return logged


@pytest.mark.changes("POST /v1/flag-templates", "PUT /v1/flag-templates/{name}", "DELETE /v1/flag-templates/{name}")
def test_a_template_with_every_part_is_made_changed_and_deleted(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "radio"})["id"]
    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    sign_in(app)
    main = app.page.get_by_role("main")
    dialog = app.dialog()
    expect(main).to_contain_text("No templates yet.")
    app.check("no-templates")

    app.button("Create").click()
    dialog.get_by_label("Name").fill("radio-change")
    dialog.get_by_label("Description").fill("A change to the radio")
    dialog.get_by_role("button", name="Add group").click()
    dialog.get_by_label("Group", exact=True).fill("lab")
    dialog.get_by_role("button", name="Add firmware").click()
    dialog.get_by_label("Version", exact=True).fill("2.0.0")
    dialog.get_by_role("button", name="Add hardware revision").click()
    dialog.get_by_label("Hardware revision 1", exact=True).fill("rev-b")
    dialog.get_by_label("Team", exact=True).fill("rad")
    dialog.get_by_role("option", name="radio (0 members)").click()
    dialog.get_by_role("button", name="Add owner").click()
    expect(dialog.get_by_role("list", name="Owners")).to_contain_text("radio")
    dialog.get_by_label("ticket").fill("UI-12")
    app.check("create")
    app.confirm("Create")

    made = row(app, "radio-change")
    for said in ["Description: A change to the radio", "Limits: firmware 2.0.0; hardware rev-b", "Owners: radio", "Details: ticket=UI-12", "Group lab: on"]:
        expect(made).to_contain_text(said)
    app.check("templates")
    assert detail(app, "create_flag_template") == {
        "name": "radio-change",
        "description": "A change to the radio",
        "limits": {"firmware": [{"exact": "2.0.0"}], "hardware": ["rev-b"]},
        "owners": [{"kind": "team", "id": team}],
        "fields": {"ticket": "UI-12"},
        "settings": {"all_devices": None, "groups": {"lab": "on"}},
    }

    # Its name opens it. Saving replaces it whole, so the form starts from all it has.
    app.button("radio-change").click()
    expect(dialog.get_by_label("Description")).to_have_value("A change to the radio")
    expect(dialog.get_by_label("ticket")).to_have_value("UI-12")
    dialog.get_by_label("All devices", exact=True).select_option("A percentage")
    dialog.get_by_label("All devices, in percent").fill("25")
    dialog.get_by_role("button", name="Remove radio").click()
    app.confirm("Save")
    expect(made).to_contain_text("All devices: 25%")
    expect(made).not_to_contain_text("Owners")
    changed = detail(app, "edit_flag_template")
    assert (changed["settings"], changed["owners"], changed["fields"]) == (
        {"all_devices": "25%", "groups": {"lab": "on"}},
        [],
        {"ticket": "UI-12"},
    )

    # It is deleted from the dialog its name opens.
    app.button("radio-change").click()
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog).to_contain_text("The flags made from it keep what it gave them")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.confirm("Delete")
    expect(main).to_contain_text("No templates yet.")
    assert detail(app, "delete_flag_template") == {"name": "radio-change"}


@pytest.mark.changes("POST /v1/flag-settings")
def test_a_change_that_only_turns_flags_off_is_applied_to_the_open_flags_made_from_it(app, seeded):
    seeded.api("POST", "/v1/groups", {"name": "vip-devices"})
    seeded.api("PUT", "/v1/groups/vip-devices/devices", {"devices": ["sensor-1", "sensor-2"]})
    seeded.api("POST", "/v1/flag-templates", {"name": "radio", "settings": {"all_devices": "on", "groups": {}}})
    for flag in ["radio-a", "radio-b", "radio-c", "radio-old"]:
        seeded.api("POST", "/v1/flags", {"name": flag, "template": "radio"})
    # A flag with its own setting for the group is skipped, and a closed one is not chosen.
    seeded.api("PUT", "/v1/flags/radio-b/settings/groups/vip-devices", {"value": "on"})
    seeded.api("PUT", "/v1/flags/radio-old/state", {"state": "dropped"})
    seeded.check_in("sensor-1", ["radio-a", "radio-b", "radio-c"], {})
    seeded.check_in("sensor-2", ["radio-a"], {})
    sign_in(app)
    dialog = app.dialog()

    app.button("radio").click()
    dialog.get_by_role("button", name="Add group").click()
    dialog.get_by_label("Group", exact=True).fill("vip-devices")
    dialog.get_by_label("Serve").select_option("Off")
    dialog.get_by_role("button", name="Save").click()
    expect(dialog).to_have_accessible_name("Apply to the flags made from radio")
    said = dialog.get_by_role("list", name="What it does")
    expect(said).to_contain_text("Sets the group vip-devices off on 2 flags: radio-a, radio-c.")
    expect(said).to_contain_text("Skips radio-b: it has its own setting for the group vip-devices, on.")
    expect(dialog).to_contain_text(
        "Changes 2 flags. Turns them off for 3 devices at their next check-in, counting a device once for each flag, and on for none."
    )
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("apply-template")
    app.confirm("Apply")

    assert detail(app, "set_settings")["flags"] == ["radio-a", "radio-c"]
    for flag, setting in [("radio-a", "off"), ("radio-b", "on"), ("radio-c", "off"), ("radio-old", None)]:
        assert seeded.api("GET", f"/v1/flags/{flag}")["settings"]["groups"].get("vip-devices") == setting, flag


def test_a_change_that_can_turn_a_device_on_is_not_offered(app, seeded):
    seeded.api("POST", "/v1/flag-templates", {"name": "radio"})
    seeded.api("POST", "/v1/flags", {"name": "radio-a", "template": "radio"})
    sign_in(app)
    dialog = app.dialog()

    app.button("radio").click()
    dialog.get_by_role("button", name="Add group").click()
    dialog.get_by_label("Group", exact=True).fill("lab")
    app.confirm("Save")
    expect(row(app, "radio")).to_contain_text("Group lab: on")
    assert "lab" not in seeded.api("GET", "/v1/flags/radio-a")["settings"]["groups"]


def test_the_last_template_is_kept_while_the_project_requires_one(app, seeded):
    seeded.api("POST", "/v1/flag-templates", {"name": "bare"})
    seeded.api("PUT", "/v1/flag-template-requirement", {"required": True})
    sign_in(app)
    dialog = app.dialog()
    expect(app.page.get_by_role("main")).to_contain_text("Every new flag in the project must be created from one of these templates")
    # The requirement is set on the project settings page.
    expect(app.button("Require")).to_have_count(0)
    expect(app.button("Stop requiring")).to_have_count(0)
    app.check("required")

    app.button("bare").click()
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("It is the project's last template")
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()
    app.check("delete-the-last")


@pytest.mark.changes("POST /v1/flags")
def test_while_a_template_is_required_the_form_offers_only_templates(app, seeded):
    seeded.api("POST", "/v1/flag-templates", {"name": "bare"})
    seeded.api("POST", "/v1/flag-templates", {"name": "quiet", "description": "Off for now"})
    seeded.api("PUT", "/v1/flag-template-requirement", {"required": True})
    app.sign_in()
    dialog = app.dialog()

    app.button("Create").click()
    template = dialog.get_by_label("Template")
    expect(template.locator("option")).to_have_text(["Choose a template", "bare", "quiet"])
    expect(dialog).to_contain_text("The project requires every new flag to be created from one of its templates.")
    dialog.get_by_label("Name").fill("dark-mode")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    template.select_option("quiet")
    expect(dialog).to_contain_text("Description: Off for now")
    expect(dialog).to_contain_text("Turns it on for none of the devices that have declared it so far.")
    app.check("create-required")

    # A template deleted while the form is open is no longer picked, and the form says so.
    seeded.api("DELETE", "/v1/flag-templates/quiet")
    app.page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")
    expect(dialog.get_by_role("alert")).to_have_text("The template quiet was deleted. Choose another.")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    expect(template.locator("option")).to_have_text(["Choose a template", "bare"])
    app.check("template-gone")
    seeded.api("POST", "/v1/flag-templates", {"name": "quiet", "description": "Off for now"})
    app.page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")
    expect(template.locator("option")).to_have_text(["Choose a template", "bare", "quiet"])
    template.select_option("quiet")
    expect(dialog.get_by_role("alert")).to_have_count(0)
    expect(dialog).to_contain_text("Turns it on for none of the devices that have declared it so far.")
    app.confirm("Create")

    expect(app.row("dark-mode")).to_contain_text("Off for now")
    made = seeded.api("GET", "/v1/flags/dark-mode")
    assert (made["template"], made["description"]) == ("quiet", "Off for now")


@pytest.mark.changes("POST /v1/flags")
def test_a_flag_from_a_template_says_what_it_turns_on_and_its_page_names_the_template(app, seeded):
    for device in ["sensor-3", "sensor-4"]:
        seeded.check_in(device, ["radio"], {})
    seeded.api("POST", "/v1/flag-templates", {"name": "everyone", "description": "Radio for all", "settings": {"all_devices": "on"}})
    app.sign_in()
    dialog = app.dialog()

    app.button("Create").click()
    template = dialog.get_by_label("Template")
    expect(template.locator("option")).to_have_text(["None", "everyone"])
    # A name in use is refused before anything is made.
    dialog.get_by_label("Name").fill("new-ui")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flag-templates/everyone/preview", 409)
    template.select_option("everyone")
    expect(dialog.get_by_role("alert")).to_contain_text("new-ui")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()

    dialog.get_by_label("Name").fill("radio")
    expect(dialog).to_contain_text("Turns it on for 2 devices that have declared it so far, at their next check-in.")
    expect(dialog).to_contain_text("Decision hooks are asked before the flag is made.")
    expect(dialog.get_by_label("Description")).to_have_attribute("placeholder", "Radio for all")
    app.check("create-from-template")
    app.confirm("Create")
    expect(app.row("radio")).to_contain_text("Radio for all")
    by, logged = app.logged("create_flag")
    assert (by, logged["template"], logged["settings"]) == ("Ada Admin", "everyone", {"all_devices": "on", "groups": {}})

    app.open("flags/radio")
    app.heading("radio")
    expect(app.page.get_by_role("main")).to_contain_text("From the template everyone")
    app.settle()
    app.check("flag-page")


@pytest.mark.changes("POST /v1/flags")
def test_a_new_flag_is_given_limits_that_narrow_its_template_s(app, seeded):
    seeded.api("POST", "/v1/flag-templates", {"name": "board-b", "limits": {"hardware": ["rev-b"]}})
    app.sign_in()
    dialog = app.dialog()

    app.button("Create").click()
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Template").select_option("board-b")
    expect(dialog).to_contain_text("Limits, which narrow those of board-b")
    dialog.get_by_role("button", name="Add firmware").click()
    dialog.get_by_label("Kind").select_option("range")
    dialog.get_by_label("Lowest").fill("2.1.0")
    dialog.get_by_role("button", name="Add hardware revision").click()
    hardware = dialog.get_by_label("Hardware revision 1", exact=True)
    # Limits the template's leave nothing of are refused before anything is made.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flag-templates/board-b/preview", 409)
    hardware.fill("rev-c")
    expect(dialog.get_by_role("alert")).to_contain_text("no hardware revision")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    dialog.get_by_role("button", name="Add hardware revision").click()
    dialog.get_by_label("Hardware revision 2", exact=True).fill("rev-b")
    expect(dialog.get_by_role("alert")).to_have_count(0)
    app.check("create-with-limits")
    app.confirm("Create")
    expect(app.row("radio")).to_be_visible()
    made = seeded.api("GET", "/v1/flags/radio")
    assert made["limits"] == {"firmware": [{"min": "2.1.0"}], "hardware": ["rev-b"]}
    by, logged = app.logged("create_flag")
    assert (by, logged["limits"]) == ("Ada Admin", made["limits"])

    # With no template, the limits are the flag's own.
    app.button("Create").click()
    dialog.get_by_label("Name").fill("sleep")
    dialog.get_by_label("Template").select_option("")
    dialog.get_by_role("button", name="Add firmware").click()
    dialog.get_by_label("Version", exact=True).fill("nightly-7")
    app.confirm("Create")
    expect(app.row("sleep")).to_be_visible()
    assert seeded.api("GET", "/v1/flags/sleep")["limits"] == {"firmware": [{"exact": "nightly-7"}], "hardware": []}


def test_a_template_a_decision_hook_refuses_makes_no_flag(app, seeded):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    seeded.api("POST", "/v1/decision-hooks", {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"})
    seeded.api("POST", "/v1/flag-templates", {"name": "everyone", "settings": {"all_devices": "on"}})
    app.sign_in()
    dialog = app.dialog()

    app.button("Create").click()
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Template").select_option("everyone")
    expect(dialog).to_contain_text("Decision hooks are asked before the flag is made.")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags")
    dialog.get_by_role("button", name="Create").click()
    refused = dialog.get_by_role("alert")
    expect(refused).to_contain_text("the decision hook 1 (https://127.0.0.1:1) gave no decision (")
    app.check("hook-refused")
    dialog.get_by_role("button", name="Cancel").click()
    assert "radio" not in [flag["name"] for flag in seeded.api("GET", "/v1/flags")["flags"]]
    assert app.logged("deny_change")[0] == "Ada Admin"


def test_only_those_who_manage_templates_are_offered_changes(app, seeded):
    seeded.api("POST", "/v1/flag-templates", {"name": "bare"})
    sign_in(app, person=VIEWER)
    rail = app.page.get_by_role("navigation", name="Pages")
    for access in [None, {"role": "admin", "groups": None, "own_flags": True}]:
        if access:
            app.limit(VIEWER, access)
        expect(row(app, "bare")).to_have_count(1)
        app.settle()
        # The name opens the template only for those who may change it.
        for change in ["Create", "bare"]:
            expect(app.button(change)).to_have_count(0)
        expect(rail.get_by_text("Flag templates")).to_have_count(0)
    app.check("viewer")

    app.limit(VIEWER, {"role": "admin", "groups": None, "own_flags": False})
    expect(rail.get_by_text("Flag templates")).to_have_count(1)
    expect(app.button("bare")).to_have_count(1)


@pytest.mark.changes("POST /v1/flag-templates")
def test_a_templates_flag_field_with_choices_is_given_one_from_a_list(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "state", "choices": ["open", "done"]})
    sign_in(app)
    dialog = app.dialog()
    app.button("Create").click()
    dialog.get_by_label("Name").fill("radio-change")
    state = dialog.get_by_label("state")
    expect(state.locator("option")).to_have_text(["No value", "open", "done"])
    state.select_option("open")
    app.check("create-with-choices")
    app.confirm("Create")
    assert detail(app, "create_flag_template")["fields"] == {"state": "open"}


@pytest.mark.changes("POST /v1/flag-templates")
def test_a_templates_details_start_each_flag_made_from_it(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    # With no flag fields, the form says where they are defined.
    app.button("Create").click()
    details = dialog.get_by_role("group", name="Details")
    expect(details).to_contain_text("The project has no flag fields. They are defined in Project settings.")
    app.check("create-no-details")
    dialog.get_by_role("button", name="Cancel").click()

    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "ticket_state", "choices": ["pending", "approved"]})
    app.page.reload()
    app.button("Create").click()
    dialog.get_by_label("Name").fill("sensor-change")
    expect(details).to_contain_text("Each flag made from the template starts with these. One left empty has no value.")
    expect(details.get_by_label("ticket", exact=True)).to_have_value("")
    details.get_by_label("ticket_state").select_option("pending")
    app.check("create-with-details")
    app.confirm("Create")
    expect(row(app, "sensor-change")).to_contain_text("Details: ticket_state=pending")
    assert detail(app, "create_flag_template")["fields"] == {"ticket_state": "pending"}

    seeded.api("POST", "/v1/flags", {"name": "adaptive-sampling", "template": "sensor-change"})
    assert seeded.api("GET", "/v1/flags/adaptive-sampling")["fields"] == {"ticket_state": "pending"}
