"""The project settings page of the web application (design/ui.md, "Pages"): what IoF knows
of the project, and the requirement that every new flag comes from a template
(design/templates.md, IOF-360)."""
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
