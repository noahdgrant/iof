"""The access page, for keys and people, and the pages for roles and teams."""
from playwright.sync_api import expect

from conftest import ADMIN, VIEWER


def test_keys(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Access")
    ui.shot("access")

    new = page.locator("form").filter(has=page.get_by_label("Kind of key"))
    new.get_by_label("name", exact=True).fill("nightly")
    new.get_by_label("Role").select_option("viewer")
    new.get_by_role("button", name="Review").click()
    ui.confirm("create-key", "Make the operator key nightly with the role viewer.")
    ui.heading("New key")
    key = page.locator("code")
    expect(key).to_be_visible()
    # The artifact is for reading pages, so even a test's key is covered in it.
    ui.shot("new-key", mask=[key])
    # The key the page shows is one the server takes.
    assert ui.server.api("GET", "/v1/flags", key=key.inner_text())["flags"]

    page.get_by_role("link", name="Back to access").click()
    expect(ui.row("nightly")).to_contain_text("viewer, for every device and every flag")
    ui.shot("key-listed")

    ui.row("nightly").get_by_role("button", name="Revoke").click()
    ui.confirm("revoke-key", "Revoke the key")
    ui.heading("Access")
    expect(ui.row("ci-script")).to_be_visible()
    expect(ui.row("nightly")).to_have_count(0)
    ui.shot("key-revoked")


def test_people_and_access(ui, seeded):
    # A person is listed once they have signed in.
    ui.sign_in(VIEWER)
    ui.page.get_by_role("button", name="Sign out").click()
    ui.heading("Sign in")
    ui.sign_in(ADMIN)
    ui.visit("Access")
    expect(ui.row("Vic Viewer")).to_contain_text("viewer, for every device and every flag")
    ui.shot("people")

    person = ui.row("Vic Viewer")
    person.get_by_label("Role").select_option("operator")
    person.get_by_label("groups, one a line").fill("lab")
    person.get_by_role("button", name="Review").click()
    ui.confirm("person-access", "the role operator, for the groups lab and every flag.")
    ui.heading("Access")
    expect(person).to_contain_text("operator, for the groups lab and every flag")
    ui.shot("person-access-set")

    key = ui.row("ci-script")
    key.get_by_label("only flags it owns").check()
    key.get_by_role("button", name="Review").click()
    ui.confirm("key-access", "the role operator, for every device and only the flags it owns.")
    ui.heading("Access")
    expect(key).to_contain_text("operator, for every device and its own flags")
    ui.shot("key-access-set")


def test_roles(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Roles")
    ui.shot("roles")

    new = page.locator("form").filter(has=page.get_by_label("name", exact=True))
    new.get_by_label("name", exact=True).fill("killer")
    new.get_by_label("flags.kill").check()
    new.get_by_role("button", name="Review").click()
    ui.confirm("create", "Make the role killer with flags.kill.")
    ui.heading("Roles")
    expect(ui.row("killer").get_by_role("cell").nth(1)).to_have_text("flags.kill")
    ui.shot("created")


def test_teams(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Teams")
    expect(page.get_by_role("main")).to_contain_text("No teams yet.")
    ui.shot("no-teams")

    new = page.locator("form").filter(has=page.get_by_label("provider group"))
    new.get_by_label("name", exact=True).fill("firmware")
    new.get_by_role("button", name="Review").click()
    ui.confirm("create", "Make the team firmware.")
    ui.heading("Teams")
    # The team's name is the value of its rename box too, so the row is found by its cell.
    team = page.locator("tbody tr").filter(has=page.get_by_role("cell", name="firmware", exact=True))
    expect(team).to_be_visible()
    ui.shot("created")

    team.get_by_label("key:1 person:2").fill("person:1")
    team.get_by_role("button", name="Set members").click()
    ui.confirm("set-members", "Set the members added by hand to the team")
    ui.heading("Teams")
    expect(team).to_contain_text("person Ada Admin")
    ui.shot("members-set")
