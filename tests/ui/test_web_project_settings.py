"""The project settings page of the web application (design/ui.md, "Pages"): what IoF knows
of the project, the requirement that every new flag comes from a template
(design/templates.md, IOF-360) and the flag fields. Standing exclusions are on the Standards
page (test_web_standards.py)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN, VIEWER


def sign_in(app, **options):
    app.sign_in(path="project-settings", heading="Project settings", **options)


def detail(app, action):
    """The latest entry of `action` in the change log, as the person's."""
    by, logged = app.logged(action)
    assert by == "Ada Admin"
    return logged


def test_the_project_its_creation_and_its_signing_key_are_shown(app, seeded):
    sign_in(app)
    about = app.page.get_by_role("region", name="Project")
    expect(about).to_contain_text("default")
    expect(about).to_contain_text("With the install")
    expect(about).to_contain_text("Key ID 1, from a key file")
    app.check("project")

    # A project the server's configuration gives no signer says so.
    seeded.api("POST", "/v1/projects", {"name": "meters"})
    app.install_admin(ADMIN)
    app.open("project-settings?project=meters")
    app.heading("Project settings")
    expect(about).to_contain_text("meters")
    expect(about).to_contain_text("None: its devices get no flag sets until the server's configuration gives it a signer")
    app.check("no-signer")


@pytest.mark.changes("PUT /v1/flag-template-requirement")
def test_the_requirement_is_set_here_and_says_why_it_would_be_refused(app, seeded):
    sign_in(app)
    dialog = app.dialog()
    requirement = app.page.get_by_role("region", name="Flag templates")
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
    expect(requirement).to_contain_text("Every new flag must be created from one of the project's templates")
    assert detail(app, "set_flag_template_requirement") == {"required": True}
    app.check("required")

    # The templates page says so, and leads back here.
    requirement.get_by_role("link", name="See the templates").click()
    app.heading("Flag templates")
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("Every new flag in the project must be created from one of these templates")
    expect(app.button("Require")).to_have_count(0)
    main.get_by_role("link", name="project settings").click()
    app.heading("Project settings")

    app.button("Stop requiring").click()
    app.confirm("Stop requiring")
    expect(requirement).to_contain_text("New flags can be created with or without a template.")
    assert detail(app, "set_flag_template_requirement") == {"required": False}


def test_the_page_is_in_the_rail_for_those_who_may_set_the_project(app, seeded):
    sign_in(app, person=VIEWER)
    rail = app.page.get_by_role("navigation", name="Pages")
    about = app.page.get_by_role("region", name="Project")
    # Anyone with a role may read the page, and is offered no change on it.
    for access in [None, {"role": "admin", "groups": ["lab"], "own_flags": False}, {"role": "admin", "groups": None, "own_flags": True}]:
        if access:
            app.limit(VIEWER, access)
        expect(about).to_contain_text("Key ID 1, from a key file")
        app.settle()
        for change in ["Require", "Stop requiring"]:
            expect(app.button(change)).to_have_count(0)
        if access is None:
            expect(rail.get_by_text("Project settings")).to_have_count(0)
    app.check("viewer")

    app.limit(VIEWER, {"role": "admin", "groups": None, "own_flags": False})
    expect(rail.get_by_text("Project settings")).to_have_count(1)
    expect(app.button("Require")).to_have_count(1)


def flag_field(app, name):
    fields = app.page.get_by_role("region", name="Flag fields")
    return fields.locator("tbody tr").filter(has=app.page.get_by_role("cell", name=name, exact=True))


@pytest.mark.changes("POST /v1/fields", "PUT /v1/fields/{on}/{name}/choices", "DELETE /v1/fields/{on}/{name}")
def test_flag_fields_are_created_given_choices_and_deleted_here(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    sign_in(app)
    dialog = app.dialog()
    fields = app.page.get_by_role("region", name="Flag fields")
    expect(fields).to_contain_text("No flag fields yet.")

    app.button("Create flag field").click()
    expect(dialog.get_by_role("heading", name="Create flag field")).to_be_visible()
    # A flag's field holds text that operators set, so the dialog asks only for its name and choices.
    expect(dialog.get_by_label("The device")).to_have_count(0)
    dialog.get_by_label("Name").fill("ticket")
    app.confirm("Create")
    assert detail(app, "create_field") == {"on": "flag", "name": "ticket"}

    app.button("Create flag field").click()
    dialog.get_by_label("Name").fill("ticket_state")
    for choice in ["pending", "approved"]:
        dialog.get_by_label("Choice to add").fill(choice)
        dialog.get_by_role("button", name="Add choice").click()
    app.check("create-flag-field")
    app.confirm("Create")
    assert detail(app, "create_field") == {"on": "flag", "name": "ticket_state", "choices": ["pending", "approved"]}
    expect(flag_field(app, "ticket")).to_contain_text("Any text")
    expect(flag_field(app, "ticket_state").locator("code")).to_have_text(["pending", "approved"])
    # A device's field is defined under Fleet, not here.
    expect(flag_field(app, "site")).to_have_count(0)
    app.check("flag-fields")

    # A list that leaves out a value a flag has is refused, naming it.
    seeded.api("PUT", "/v1/flags/new-ui/fields", {"fields": {"ticket_state": "pending"}})
    app.button("Edit ticket_state").click()
    expect(dialog.get_by_role("heading", name="Edit ticket_state")).to_be_visible()
    dialog.get_by_role("button", name="Remove pending").click()
    dialog.get_by_label("Choice to add").fill("rejected")
    dialog.get_by_role("button", name="Add choice").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/fields/flag/ticket_state/choices", 409)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text('"pending"')
    app.check("flag-field-choices-refused")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Edit ticket_state").click()
    dialog.get_by_label("Choice to add").fill("rejected")
    dialog.get_by_role("button", name="Add choice").click()
    app.confirm("Save")
    assert detail(app, "set_field_choices") == {"on": "flag", "name": "ticket_state", "choices": ["pending", "approved", "rejected"]}
    expect(flag_field(app, "ticket_state").locator("code")).to_have_text(["pending", "approved", "rejected"])

    app.button("Delete ticket").click()
    expect(dialog).to_contain_text("Deletes the flag field and its value on every flag that has one.")
    app.confirm("Delete")
    expect(flag_field(app, "ticket")).to_have_count(0)
    assert detail(app, "delete_field") == {"on": "flag", "name": "ticket", "values_removed": 0}


def test_only_an_unlimited_admin_is_offered_changes_to_flag_fields(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "flag", "name": "ticket"})
    sign_in(app, person=VIEWER)
    for access in [None, {"role": "admin", "groups": None, "own_flags": True}]:
        if access:
            app.limit(VIEWER, access)
        expect(flag_field(app, "ticket")).to_have_count(1)
        app.settle()
        for change in ["Create flag field", "Edit ticket", "Delete ticket"]:
            expect(app.button(change)).to_have_count(0)
    app.check("flag-fields-viewer")

    # The server tells the fields to nobody limited to groups, so the page does not ask for them.
    app.limit(VIEWER, {"role": "admin", "groups": ["lab"], "own_flags": False})
    expect(app.page.get_by_role("region", name="Project")).to_contain_text("Key ID 1")
    expect(app.page.get_by_role("region", name="Flag fields")).to_have_count(0)
