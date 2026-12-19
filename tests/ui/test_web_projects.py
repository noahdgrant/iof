"""The projects page of the web application, the install's change log, and renaming a project
in its settings (design/ui.md, "Pages"; design/projects.md)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN


@pytest.mark.changes("POST /v1/projects")
def test_a_project_is_made_and_opened_and_the_installs_changes_listed(app, seeded):
    app.sign_in()
    app.system_admin(ADMIN)
    app.page.get_by_role("link", name="Projects").click()
    app.heading("Projects")
    expect(app.names()).to_have_text(["default"])
    changes = app.page.get_by_role("list", name="Changes to the install").get_by_role("listitem")
    expect(changes.first).to_contain_text("made Ada Admin a system admin")

    dialog = app.dialog()
    app.button("Create").click()
    dialog.get_by_label("Name").fill("water meters")
    app.watch.expect_refusal(f"{seeded.url}/api/v1/projects", 400)
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_be_visible()
    app.check("create-refused")
    dialog.get_by_label("Name").fill("meters")
    app.confirm("Create")
    expect(app.names()).to_have_text(["default", "meters"])
    expect(changes.first).to_contain_text("Ada Admin created the project meters")
    changes.first.locator("summary").click()
    expect(changes.first).to_contain_text('"name": "meters"')
    expect(changes.first).to_contain_text("Made by a person")
    changes.nth(1).locator("summary").click()
    expect(changes.nth(1)).to_contain_text("Made with a key")
    app.check("projects")
    entry = seeded.api("GET", "/v1/install/change-log")["entries"][-1]
    assert (entry["by"], entry["action"], entry["detail"]) == ("Ada Admin", "create_project", {"name": "meters"})

    app.page.get_by_role("main").get_by_role("link", name="meters").click()
    app.listed()
    assert app.page.url == f"{seeded.url}/flags?project=meters"
    # What is made in it is in it alone.
    app.settle()
    app.open("teams?project=meters")
    app.button("Create").click()
    expect(app.dialog()).to_contain_text("In the project meters")
    app.dialog().get_by_label("Name").fill("firmware")
    app.confirm("Create")
    expect(app.row("firmware")).to_be_visible()
    assert seeded.api("GET", "/v1/teams")["teams"] == []


@pytest.mark.changes("PUT /v1/projects/{name}/name")
def test_a_project_is_renamed_in_its_settings_and_keeps_what_it_holds(app, server):
    server.api("POST", "/v1/projects", {"name": "demo"})
    server.api("POST", "/v1/flags", {"name": "new-ui"}, project="demo")
    app.sign_in()
    app.system_admin(ADMIN)
    app.open("projects")
    app.heading("Projects")
    expect(app.row("default")).to_contain_text("Default")
    expect(app.page.get_by_role("main")).to_contain_text("A project is renamed in its settings.")
    expect(app.page.get_by_role("main").get_by_role("button", name="Rename")).to_have_count(0)

    app.open("project-settings?project=demo")
    app.heading("Project settings")
    app.button("Rename").click()
    dialog = app.dialog()
    expect(dialog.get_by_label("Name", exact=True)).to_have_value("demo")
    expect(dialog.get_by_role("button", name="Rename")).to_be_disabled()
    dialog.get_by_label("Name", exact=True).fill("heat-pumps")
    app.check("rename")
    app.confirm("Rename")

    # The page follows the project to its new name.
    expect(app.page).to_have_url(f"{server.url}/project-settings?project=heat-pumps")
    expect(app.page.get_by_role("region", name="Project")).to_contain_text("heat-pumps")
    assert app.installed_log("rename_project") == ("Ada Admin", {"from": "demo", "to": "heat-pumps"})
    flags = server.api("GET", "/v1/flags", project="heat-pumps")["flags"]
    assert [flag["name"] for flag in flags] == ["new-ui"]

    app.open("projects")
    expect(app.names()).to_have_text(["default", "heat-pumps"])
    changes = app.page.get_by_role("list", name="Changes to the install").get_by_role("listitem")
    expect(changes.first).to_contain_text("Ada Admin renamed the project demo to heat-pumps")


def test_older_changes_to_the_install_are_shown_on_request(app, server):
    for number in range(25):
        server.api("POST", "/v1/projects", {"name": f"site-{number:02}"})
    app.sign_in()
    app.system_admin(ADMIN)
    app.open("projects")
    app.heading("Projects")
    changes = app.page.get_by_role("list", name="Changes to the install").get_by_role("listitem")
    expect(changes).to_have_count(20)
    app.button("Show older changes").click()
    expect(changes.filter(has_text="site-00")).to_be_visible()
    expect(app.button("Show older changes")).to_have_count(0)


def test_a_projects_admin_does_not_manage_the_install(app, server):
    app.sign_in()
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("Projects")).to_have_count(0)
    app.open("projects")
    app.heading("Projects")
    expect(app.page.get_by_role("main")).to_contain_text("Only system admins manage projects.")
    expect(app.button("Create")).to_have_count(0)
    app.check("not-a-system-admin")


@pytest.mark.changes("PUT /v1/projects/{name}/name")
def test_the_default_project_is_renamed_and_stays_the_default(app, server):
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    app.sign_in()
    app.system_admin(ADMIN)
    app.open("project-settings")
    app.heading("Project settings")

    app.button("Rename").click()
    expect(app.dialog()).to_contain_text("It stays the default project")
    app.dialog().get_by_label("Name", exact=True).fill("main")
    app.confirm("Rename")
    # A page that names no project is of it under its new name.
    expect(app.page.get_by_role("region", name="Project")).to_contain_text("main")
    assert app.page.url == f"{server.url}/project-settings"

    app.open("projects")
    expect(app.names()).to_have_text(["main"])
    expect(app.row("main")).to_contain_text("Default")
    app.page.get_by_role("main").get_by_role("link", name="main").click()
    app.listed()
    assert app.page.url == f"{server.url}/flags"
    expect(app.names()).to_have_text(["new-ui"])
