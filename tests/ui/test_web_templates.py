"""Flag templates in the web application (design/templates.md, IOF-362): the page that manages
them and the project's requirement, the new-flag form that offers them, and a flag's page,
which names the template it came from."""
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
    dialog.get_by_label("Hardware revisions it works on, one a line").fill("rev-b")
    dialog.get_by_label("Team", exact=True).fill("rad")
    dialog.get_by_role("option", name="radio (0 members)").click()
    dialog.get_by_role("button", name="Add owner").click()
    expect(dialog.get_by_role("list", name="Owners")).to_contain_text("radio")
    dialog.get_by_label("ticket").fill("UI-12")
    app.check("create")
    app.confirm("Create")

    made = row(app, "radio-change")
    for said in ["Description: A change to the radio", "Limits: firmware 2.0.0; hardware rev-b", "Owners: radio", "Fields: ticket UI-12", "Group lab: on"]:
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

    # Saving replaces it whole, so the form starts from all it has.
    app.change("radio-change", "Edit")
    expect(dialog.get_by_label("Description")).to_have_value("A change to the radio")
    expect(dialog.get_by_label("ticket")).to_have_value("UI-12")
    dialog.get_by_label("All devices", exact=True).select_option("A percentage")
    dialog.get_by_label("All devices, in percent").fill("25")
    dialog.get_by_role("button", name="Remove radio").click()
    app.confirm("Save")
    expect(made).to_contain_text("All devices: 25%")
    expect(made).not_to_contain_text("Owners")
    changed = detail(app, "set_flag_template")
    assert (changed["settings"], changed["owners"], changed["fields"]) == (
        {"all_devices": "25%", "groups": {"lab": "on"}},
        [],
        {"ticket": "UI-12"},
    )

    app.change("radio-change", "Delete")
    expect(dialog).to_contain_text("The flags made from it keep what it gave them")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.confirm("Delete")
    expect(main).to_contain_text("No templates yet.")
    assert detail(app, "delete_flag_template") == {"name": "radio-change"}


@pytest.mark.changes("PUT /v1/flag-template-requirement")
def test_the_requirement_is_set_and_says_why_it_would_be_refused(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    requirement = app.page.get_by_role("region", name="Requirement")
    expect(requirement).to_contain_text("New flags can be created with or without a template.")

    # It can't be turned on while the project has no template.
    app.button("Require").click()
    expect(dialog.get_by_role("alert")).to_contain_text("The project has no template to require. Create one first.")
    expect(dialog.get_by_role("button", name="Require")).to_be_disabled()
    app.check("require-with-none")
    dialog.get_by_role("button", name="Cancel").click()

    seeded.api("POST", "/v1/flag-templates", {"name": "bare"})
    app.page.reload()
    app.button("Require").click()
    expect(dialog).to_contain_text("Every new flag in the project must then be created from one of its templates")
    app.confirm("Require")
    expect(requirement).to_contain_text("Every new flag in the project must be created from one of these templates")
    assert detail(app, "set_flag_template_requirement") == {"required": True}
    app.check("required")

    # Nor can the last template be deleted while it is on.
    app.change("bare", "Delete")
    expect(dialog.get_by_role("alert")).to_contain_text("It is the project's last template")
    expect(dialog.get_by_role("button", name="Delete")).to_be_disabled()
    app.check("delete-the-last")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Stop requiring").click()
    app.confirm("Stop requiring")
    expect(requirement).to_contain_text("New flags can be created with or without a template.")
    assert detail(app, "set_flag_template_requirement") == {"required": False}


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
        for change in ["Create", "Require", "Change bare"]:
            expect(app.button(change)).to_have_count(0)
        expect(rail.get_by_text("Flag templates")).to_have_count(0)
    app.check("viewer")

    app.limit(VIEWER, {"role": "admin", "groups": None, "own_flags": False})
    expect(rail.get_by_text("Flag templates")).to_have_count(1)
    expect(app.button("Change bare")).to_have_count(1)
