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
    return app.page.get_by_role("table", name=table).locator("tbody tr td:first-child a")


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

    # A row has no menu of changes: its page has them.
    expect(app.page.get_by_role("button", name="Actions for nightly")).to_have_count(0)
    app.open_row("nightly")
    main = app.page.get_by_role("main")
    # The key has been used, to read the devices, and has changed nothing.
    expect(main).to_contain_text("Last usedjust now")
    expect(main).to_contain_text("Nothing yet.")
    app.check("key-page")

    app.button("Set access").click()
    expect(role(dialog, "Viewer")).to_be_checked()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    role(dialog, "Editor").check()
    app.check("key-role")
    app.confirm("Save")
    expect(main).to_contain_text("RoleEditor")
    by, detail = app.logged("set_key_access")
    assert (by, detail["role"]) == ("Ada Admin", "editor")
    assert "groups" not in detail

    app.button("Revoke").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("revoke")
    app.confirm("Revoke")
    # A revoked key is no longer listed, so the list takes the place of its page.
    app.heading("Access")
    expect(app.row("nightly")).to_have_count(0)
    assert app.logged("revoke_key")[0] == "Ada Admin"


def test_a_keys_page_says_when_it_was_used_and_what_it_changed(app, staffed):
    made = staffed.api("POST", "/v1/keys", {"name": "builder", "kind": "operator", "role": "editor"})
    sign_in(app)
    app.open_row("builder")
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("Last usedNever")

    # What the key does is in the page's log, and when it did it is the key's last use.
    for number in range(51):
        staffed.api("POST", "/v1/flags", {"name": f"made-{number:02}"}, key=made["key"])
    staffed.api("POST", "/v1/flags", {"name": "by-ada"})
    app.settle()
    app.page.reload()
    app.heading("builder")
    expect(main).to_contain_text("Last usedjust now")
    changes = app.page.get_by_role("table", name="Changes made")
    expect(app.shown("Changes made")).to_have_text("50 of 51 changes")
    expect(changes.locator("tbody tr")).to_have_count(50)
    expect(main).not_to_contain_text("by-ada")
    app.page.get_by_role("navigation", name="Pages of changes made").get_by_role("button", name="Next").click()
    expect(changes.locator("tbody tr")).to_have_count(1)
    app.check("key-log")


def test_the_page_of_a_key_for_one_who_may_not_see_access_says_so(app, staffed):
    app.sign_in(VIEWER, path="keys/1", heading="Key 1")
    expect(app.page.get_by_role("main")).to_contain_text("You can't see who has access.")
    expect(app.page.get_by_role("main").get_by_role("button")).to_have_count(0)
    app.check("key-viewer")


def test_a_connector_key_and_a_system_admin_key_have_no_role_to_set(app, staffed):
    sign_in(app)
    app.open_row("gateway")
    expect(app.page.get_by_role("main")).to_contain_text("RoleConnector")
    expect(app.button("Set access")).to_have_count(0)
    expect(app.button("Revoke")).to_be_visible()
    app.check("connector-key")


@pytest.mark.parametrize("id", ["99", "abc"])
def test_a_key_the_project_does_not_have_says_so(app, staffed, id):
    app.sign_in(path=f"keys/{id}", heading=f"Key {id}")
    expect(app.page.get_by_role("main")).to_contain_text(f"This project has no key {id}.")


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
def test_a_persons_role_is_set_from_their_page(app, staffed):
    vic = app.id_of(VIEWER)
    team = staffed.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    staffed.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "person", "id": vic}]})
    staffed.api("PUT", f"/v1/flags/fast-boot/owners/person/{vic}")
    sign_in(app)
    # A row has no menu of changes: its page has them.
    expect(app.page.get_by_role("button", name="Actions for Vic Viewer")).to_have_count(0)
    app.open_row("Vic Viewer")
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("RoleViewer")
    expect(main).to_contain_text("Access fromIdentity provider")
    expect(main).to_contain_text("TeamsfirmwareFlags they ownfast-boot")
    expect(main).to_contain_text("Nothing yet.")
    app.check("person-page")

    dialog = app.dialog()
    app.button("Set access").click()
    expect(dialog).to_contain_text("Their access comes from the identity provider.")
    expect(role(dialog, "Viewer")).to_be_checked()
    role(dialog, "Project admin").check()
    app.check("person-access")
    app.confirm("Save")

    expect(main).to_contain_text("RoleProject admin")
    expect(main).to_contain_text("Access fromIoF")
    by, detail = app.logged("set_person_access")
    assert (by, detail["role"]) == ("Ada Admin", "project_admin")
    # A project admin makes nobody a system admin, and its page has no such button.
    expect(app.button("Make system admin")).to_have_count(0)


# Makes `count` flags in the signed-in person's own session, as the pages would.
MAKE_FLAGS = """async (count) => {
  const { csrf } = await (await fetch("/api/session")).json();
  for (let number = 0; number < count; number++) {
    const name = `made-${String(number).padStart(2, "0")}`;
    const made = await fetch("/api/v1/flags", {
      method: "POST",
      headers: { "X-IoF-CSRF": csrf, "Content-Type": "application/json" },
      body: JSON.stringify({ name }),
    });
    // Read whole, so the browser counts the request as done.
    const answer = await made.text();
    if (!made.ok) throw new Error(answer);
  }
}"""


def test_a_persons_page_shows_what_they_changed_a_page_at_a_time(app, staffed):
    sign_in(app)
    app.page.evaluate(MAKE_FLAGS, 51)
    # A change of another holder's is not theirs.
    staffed.api("POST", "/v1/flags", {"name": "by-the-seed-key"})
    app.open(f"people/{app.id_of(ADMIN)}")
    app.heading("Ada Admin")
    main = app.page.get_by_role("main")
    changes = app.page.get_by_role("table", name="Changes made")
    expect(app.shown("Changes made")).to_have_text("50 of 51 changes")
    expect(changes.locator("tbody tr")).to_have_count(50)
    expect(changes).to_contain_text("made-50")
    expect(main).not_to_contain_text("by-the-seed-key")
    app.check("person-log")
    app.page.get_by_role("navigation", name="Pages of changes made").get_by_role("button", name="Next").click()
    expect(changes.locator("tbody tr")).to_have_count(1)
    expect(changes).to_contain_text("made-00")


@pytest.mark.parametrize("id", ["99", "abc"])
def test_a_person_the_project_does_not_have_says_so(app, staffed, id):
    app.sign_in(path=f"people/{id}", heading=f"Person {id}")
    expect(app.page.get_by_role("main")).to_contain_text(f"This project has no person {id}.")


def test_the_page_of_a_person_who_may_not_see_access_has_nothing(app, staffed):
    app.sign_in(VIEWER, path="people/1", heading="Person 1")
    expect(app.page.get_by_role("main")).to_contain_text("You can't see who has access.")
    expect(app.page.get_by_role("main").get_by_role("button")).to_have_count(0)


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
    app.open_row("Vic Viewer")
    expect(app.button("Set access")).to_be_visible()
    app.check("system-admin-offered")
    app.button("Make system admin").click()
    expect(app.dialog()).to_be_visible()
    app.check("system-admin")
    app.confirm("Make system admin")
    expect(app.page.get_by_role("main")).to_contain_text("RoleSystem admin")
    vic = app.id_of(VIEWER)
    by, action, detail = last()
    assert (by, action, detail["id"], detail["system_admin"]) == ("Ada Admin", "set_system_admin", vic, True)

    # Their role is not set in a project.
    expect(app.button("Set access")).to_have_count(0)
    app.button("Remove system admin").click()
    app.confirm("Remove")
    expect(app.page.get_by_role("main")).to_contain_text("RoleViewer")
    assert (last()[2]["id"], last()[2]["system_admin"]) == (vic, False)

    # A system admin makes no system admin key either: a person is made one instead.
    app.open("access")
    app.heading("Access")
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
    with app.page.expect_response(session):
        app.dialog().get_by_role("button", name="Create").click()

    made = app.page.get_by_role("dialog", name="Key bridge")
    expect(made.get_by_label("Value")).not_to_have_value("")
    app.until(lambda: held, "the keys read again")
    app.at_rest()
    expect(made.get_by_label("Value")).not_to_have_value("")
    app.heading("Access")
    app.page.unroute("**/api/v1/keys?*")
    for route in held:
        route.continue_()
    made.get_by_role("button", name="Done").click()
    expect(app.row("bridge")).to_be_visible()


def test_access_changed_while_it_is_edited_is_said(app, staffed):
    sign_in(app)
    app.open_row("Vic Viewer")
    app.button("Set access").click()
    dialog = app.dialog()
    role(dialog, "Editor").check()
    expect(dialog).not_to_contain_text("changed since")
    staffed.api("PUT", f"/v1/people/{app.id_of(VIEWER)}/access", {"role": "project_admin"})
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
