"""The access page of the web application: the people, the keys and the role of each
(design/ui.md, "Pages"; design/roles.md)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN, EDITOR, VIEWER


def sign_in(app, **options):
    app.sign_in(path="access", heading="Access", **options)


@pytest.fixture
def staffed(app, seeded):
    """Vic, a viewer by the identity provider's groups, has signed in and out."""
    app.sign_in(VIEWER)
    app.settings()
    app.page.get_by_role("menuitem", name="Sign out").click()
    app.heading("Sign in")
    seeded.api("POST", "/v1/groups", {"name": "north"})
    return seeded


def colour(app, row, role):
    """The background colour of the badge that shows `role` on the row of `row`."""
    return app.row(row).get_by_text(role, exact=True).evaluate("badge => getComputedStyle(badge).backgroundColor")


def names(app, table):
    return app.page.get_by_role("table", name=table).locator("tbody tr td:first-child span:first-child")


def test_people_and_keys_are_searched_sorted_and_paged_apart(app, staffed):
    sign_in(app)
    expect(names(app, "People")).to_have_text(["Ada Admin", "Vic Viewer"])
    expect(names(app, "Keys")).to_have_text(["ci-script", "gateway"])
    expect(app.row("Vic Viewer")).to_contain_text("ViewerIdentity provider")
    expect(app.row("ci-script")).to_contain_text("Editor")
    expect(app.row("gateway")).to_contain_text("Connector")
    app.check("access")

    app.page.get_by_role("search", name="Find people").get_by_label("Search").fill("vic")
    expect(names(app, "People")).to_have_text(["Vic Viewer"])
    app.page.get_by_role("search", name="Find keys").get_by_label("Search").fill("gate")
    expect(names(app, "Keys")).to_have_text(["gateway"])
    expect(names(app, "People")).to_have_text(["Vic Viewer"])
    assert app.page.url.endswith("/access?q=vic&keys_q=gate")
    app.page.get_by_role("search", name="Find keys").get_by_label("Search").fill("nothing")
    expect(app.page.get_by_role("main")).to_contain_text("No keys match.")

    app.settle()
    app.open("access")
    app.button("Key").click()
    expect(names(app, "Keys")).to_have_text(["gateway", "ci-script"])
    app.button("Person").click()
    expect(names(app, "People")).to_have_text(["Vic Viewer", "Ada Admin"])

    for number in range(50):
        staffed.api("POST", "/v1/keys", {"name": f"script-{number:02}", "kind": "operator", "role": "viewer"})
    app.settle()
    app.open("access")
    expect(app.shown("Keys")).to_have_text("50 of 52 keys")
    app.page.get_by_role("navigation", name="Pages of keys").get_by_role("button", name="Next").click()
    expect(names(app, "Keys")).to_have_count(2)
    expect(app.shown("People")).to_have_text("2 of 2 people")


def role(dialog, name):
    """The choice of the role `name` in the dialog's form."""
    return dialog.get_by_role("group", name="Role").get_by_role("radio", name=name, exact=True)


@pytest.mark.changes("POST /v1/keys", "PUT /v1/keys/{id}/access", "DELETE /v1/keys/{id}")
def test_a_key_is_made_shown_once_given_a_role_and_revoked(app, staffed):
    sign_in(app)
    dialog = app.dialog()
    app.button("Create").click()
    create = dialog.get_by_role("button", name="Create")
    dialog.get_by_label("Name").fill("ci-script")
    # It has no role yet, and IoF chooses none.
    expect(create).to_be_disabled()
    # The three roles of a project are offered, each with what it may do.
    expect(dialog.get_by_role("group", name="Role").get_by_role("radio")).to_have_count(3)
    for name in ["Viewer", "Editor", "Project admin"]:
        expect(role(dialog, name)).not_to_be_checked()
    role(dialog, "Viewer").check()
    # Nobody makes a system admin key here: a person is made a system admin instead.
    expect(dialog.get_by_label("Kind").get_by_role("option")).to_have_text(["Operator", "Connector"])
    app.watch.expect_refusal(f"{staffed.url}/api/v1/keys", 409)
    create.click()
    expect(dialog.get_by_role("alert")).to_contain_text("ci-script")
    dialog.get_by_label("Name").fill("nightly")
    app.check("create-key")
    create.click()

    made = app.page.get_by_role("dialog", name="Key nightly")
    box = made.get_by_label("Value")
    expect(box).to_be_visible()
    key = box.input_value()
    # A picture of the page is kept, so even a test's key is covered in it.
    app.check("new-key", mask=[box])
    # A viewer reaches every device of the project.
    assert sorted(device["id"] for device in staffed.api("GET", "/v1/devices", key=key)["devices"]) == ["sensor-1", "sensor-2"]
    made.get_by_role("button", name="Done").click()
    expect(dialog).to_have_count(0)
    assert key not in app.page.content()
    assert app.logged("create_key")[0] == "Ada Admin"
    assert app.logged("create_key")[1]["role"] == "viewer"
    expect(app.row("nightly")).to_contain_text("ViewerAda Admin")

    app.change("nightly", "Set access")
    expect(role(dialog, "Viewer")).to_be_checked()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    role(dialog, "Editor").check()
    app.check("key-role")
    app.confirm("Save")
    expect(app.row("nightly")).to_contain_text("EditorAda Admin")
    by, detail = app.logged("set_key_access")
    assert (by, detail["role"]) == ("Ada Admin", "editor")
    assert "groups" not in detail
    # Closing the dialog leaves the keyboard where it was.
    expect(app.button("Actions for nightly")).to_be_focused()

    app.change("nightly", "Revoke")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("revoke")
    app.confirm("Revoke")
    expect(app.row("nightly")).to_have_count(0)
    assert app.logged("revoke_key")[0] == "Ada Admin"
    # The row is gone, so the keyboard goes on from its table.
    expect(app.page.get_by_role("region").filter(has=app.page.get_by_role("table", name="Keys"))).to_be_focused()


def test_a_key_is_copied_and_lost_on_leaving(app, staffed):
    app.page.context.grant_permissions(["clipboard-read", "clipboard-write"])
    sign_in(app)
    app.button("Create").click()
    app.dialog().get_by_label("Name").fill("bridge")
    app.dialog().get_by_label("Kind").select_option("Connector")
    expect(app.dialog().get_by_role("group", name="Role")).to_have_count(0)
    app.dialog().get_by_role("button", name="Create").click()
    made = app.page.get_by_role("dialog", name="Key bridge")
    key = made.get_by_label("Value").input_value()
    made.get_by_role("button", name="Copy").click()
    expect(made.get_by_role("status")).to_have_text("Copied.")
    assert app.page.evaluate("navigator.clipboard.readText()") == key
    stored = "JSON.stringify([{...localStorage}, {...sessionStorage}, history.state, location.href])"
    assert key not in app.page.evaluate(stored)

    app.settle()
    app.page.reload()

    expect(app.row("bridge")).to_contain_text("Connector")
    expect(app.dialog()).to_have_count(0)


@pytest.mark.changes("PUT /v1/people/{id}/access")
def test_a_persons_role_is_set(app, staffed):
    sign_in(app)
    dialog = app.dialog()
    app.change("Vic Viewer", "Set access")
    expect(dialog).to_contain_text("Their access comes from the identity provider.")
    expect(role(dialog, "Viewer")).to_be_checked()
    role(dialog, "Project admin").check()
    app.check("person-access")
    app.confirm("Save")

    expect(app.row("Vic Viewer")).to_contain_text("Project adminIoF")
    by, detail = app.logged("set_person_access")
    assert (by, detail["role"]) == ("Ada Admin", "project_admin")
    # A project admin makes nobody a system admin.
    app.button("Actions for Vic Viewer").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Set access"])


def test_a_persons_role_is_shown_in_each_project(app, staffed):
    """Meg, an editor by the identity provider's groups, signs in; Vic is given another role
    in a second project, which Ada is a project admin of too."""
    staffed.api("POST", "/v1/projects", {"name": "meters"})
    app.sign_in(EDITOR)
    app.settings()
    app.page.get_by_role("menuitem", name="Sign out").click()
    app.heading("Sign in")
    sign_in(app)
    staffed.api("PUT", f"/v1/people/{app.id_of(VIEWER)}/access", {"role": "editor"}, project="meters")
    staffed.api("PUT", f"/v1/people/{app.id_of(ADMIN)}/access", {"role": "project_admin"}, project="meters")

    expect(app.row("Vic Viewer")).to_contain_text("ViewerIdentity provider")
    expect(app.row("Meg Editor")).to_contain_text("EditorIdentity provider")
    expect(app.row("Ada Admin")).to_contain_text("Project adminIdentity provider")
    # Each role is a badge, and each of its own colour.
    colours = [colour(app, "Vic Viewer", "Viewer"), colour(app, "Meg Editor", "Editor"), colour(app, "Ada Admin", "Project admin")]
    assert "rgba(0, 0, 0, 0)" not in colours and len(set(colours)) == 3, colours
    app.check("roles")

    app.open("access?project=meters")
    app.listed("Access", "People")
    expect(app.row("Vic Viewer")).to_contain_text("EditorIoF")
    # The identity provider's groups give Meg a role in the default project alone.
    expect(app.row("Meg Editor")).to_contain_text("No role")
    app.check("roles-in-another-project")


@pytest.mark.changes("PUT /v1/people/{id}/system-admin")
def test_a_system_admin_makes_people_system_admins(app, staffed):
    def last():
        entry = staffed.api("GET", "/v1/install/change-log")["entries"][-1]
        return entry["by"], entry["action"], entry["detail"]

    sign_in(app)
    app.system_admin(ADMIN)
    expect(app.row("Ada Admin")).to_contain_text("System admin")
    # The system admin's badge is of a colour no other role has.
    others = [colour(app, "Vic Viewer", "Viewer"), colour(app, "ci-script", "Editor")]
    assert colour(app, "Ada Admin", "System admin") not in [*others, "rgba(0, 0, 0, 0)"], others
    # A system admin is offered the fourth role, a person's own setting, beside the
    # project's three.
    app.button("Actions for Vic Viewer").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Set access", "Make system admin"])
    # An open menu hides the rest of the page from screen readers and holds the focus, so
    # the rule that says the hidden page must hold no focusable control is left out here.
    expect(app.page.locator("[role=menu]:focus, [role=menu] :focus")).to_have_count(1)
    app.check("system-admin-offered", without=["aria-hidden-focus"])
    app.page.get_by_role("menuitem", name="Make system admin", exact=True).click()
    expect(app.dialog()).to_be_visible()
    app.check("system-admin")
    app.confirm("Make system admin")
    expect(app.row("Vic Viewer")).to_contain_text("System admin")
    vic = app.id_of(VIEWER)
    by, action, detail = last()
    assert (by, action, detail["id"], detail["system_admin"]) == ("Ada Admin", "set_system_admin", vic, True)

    # Their role is not set in a project.
    app.button("Actions for Vic Viewer").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Remove system admin"])
    app.page.get_by_role("menuitem").click()
    app.confirm("Remove")
    expect(app.row("Vic Viewer")).to_contain_text("Viewer")
    assert (last()[2]["id"], last()[2]["system_admin"]) == (vic, False)

    # A system admin makes no system admin key either: a person is made one instead.
    app.button("Create").click()
    expect(app.dialog().get_by_label("Kind").get_by_role("option")).to_have_text(["Operator", "Connector"])
    app.check("system-admin-key-kinds")


def test_a_viewer_is_shown_nobodys_access(app, seeded):
    app.sign_in(VIEWER)
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("Access", exact=True)).to_have_count(0)
    app.open("access")
    app.heading("Access")
    expect(app.page.get_by_role("main")).to_contain_text("You can't see who has access.")
    expect(app.button("Create")).to_have_count(0)
    app.check("viewer")


def test_a_new_key_is_shown_though_the_session_cannot_be_read_again(app, staffed):
    sign_in(app)
    app.button("Create").click()
    app.dialog().get_by_label("Name").fill("bridge")
    app.dialog().get_by_label("Kind").select_option("Connector")
    app.settle()
    session = f"{staffed.url}/api/session"
    app.watch.expect_refusal(session, 500)
    app.page.route(session, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))
    # Reading the keys again never ends, and the new one is shown all the same.
    held = []
    app.page.route("**/api/v1/keys?*", lambda route: held.append(route))
    app.dialog().get_by_role("button", name="Create").click()

    made = app.page.get_by_role("dialog", name="Key bridge")
    expect(made.get_by_label("Value")).not_to_have_value("")
    app.page.wait_for_timeout(500)
    expect(made.get_by_label("Value")).not_to_have_value("")
    app.heading("Access")
    app.page.unroute("**/api/v1/keys?*")
    for route in held:
        route.continue_()
    made.get_by_role("button", name="Done").click()
    expect(app.row("bridge")).to_be_visible()


def test_access_changed_while_it_is_edited_is_said(app, staffed):
    sign_in(app)
    app.change("Vic Viewer", "Set access")
    dialog = app.dialog()
    role(dialog, "Editor").check()
    expect(dialog).not_to_contain_text("changed since")
    staffed.api("PUT", f"/v1/people/{app.id_of(VIEWER)}/access", {"role": "project_admin"})
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
