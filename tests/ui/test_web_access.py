"""The access page of the web application: the people, the keys and what each may do
(design/ui.md, "Pages"; design/roles.md)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN, VIEWER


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


def names(app, table):
    return app.page.get_by_role("table", name=table).locator("tbody tr td:first-child span:first-child")


def test_people_and_keys_are_searched_sorted_and_paged_apart(app, staffed):
    sign_in(app)
    expect(names(app, "People")).to_have_text(["Ada Admin", "Vic Viewer"])
    expect(names(app, "Keys")).to_have_text(["ci-script", "gateway"])
    expect(app.row("Vic Viewer")).to_contain_text("viewerEvery deviceEvery flagIdentity provider")
    expect(app.row("gateway")).to_contain_text("ConnectorCheck-ins only")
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


@pytest.mark.changes("POST /v1/keys", "PUT /v1/keys/{id}/access", "DELETE /v1/keys/{id}")
def test_a_key_is_made_shown_once_limited_and_revoked(app, staffed):
    sign_in(app)
    dialog = app.dialog()
    app.button("Create").click()
    create = dialog.get_by_role("button", name="Create")
    dialog.get_by_label("Name").fill("ci-script")
    # It has no role yet, and IoF chooses none.
    expect(create).to_be_disabled()
    dialog.get_by_label("Role").select_option("viewer")
    # A project's admin makes no install admin key.
    expect(dialog.get_by_label("Kind").get_by_role("option")).to_have_text(["Operator", "Connector"])
    app.watch.expect_refusal(f"{staffed.url}/api/v1/keys", 409)
    create.click()
    expect(dialog.get_by_role("alert")).to_contain_text("ci-script")
    dialog.get_by_label("Name").fill("nightly")
    dialog.get_by_label("Devices").select_option("Only devices in some groups")
    expect(create).to_be_disabled()
    dialog.get_by_role("checkbox", name="lab").check()
    app.check("create-key")
    create.click()

    made = app.page.get_by_role("dialog", name="Key nightly")
    box = made.get_by_label("Value")
    expect(box).to_be_visible()
    key = box.input_value()
    # A picture of the page is kept, so even a test's key is covered in it.
    app.check("new-key", mask=[box])
    assert staffed.api("GET", "/v1/devices", key=key)["devices"][0]["id"] == "sensor-1"
    made.get_by_role("button", name="Done").click()
    expect(dialog).to_have_count(0)
    assert key not in app.page.content()
    assert app.logged("create_key")[0] == "Ada Admin"
    assert app.logged("create_key")[1]["groups"] == ["lab"]
    expect(app.row("nightly")).to_contain_text("viewerlabEvery flagAda Admin")

    app.change("nightly", "Set access")
    expect(dialog.get_by_label("Role")).to_have_value("viewer")
    expect(dialog.get_by_role("checkbox", name="lab")).to_be_checked()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Flags").select_option("Only flags owned directly or through a team")
    app.confirm("Save")
    expect(app.row("nightly")).to_contain_text("viewerlabOwn flags only")
    by, detail = app.logged("set_key_access")
    assert (by, detail["role"], detail["groups"], detail["own_flags"]) == ("Ada Admin", "viewer", ["lab"], True)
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
    expect(app.dialog().get_by_label("Role")).to_have_count(0)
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
def test_a_persons_access_is_set(app, staffed):
    sign_in(app)
    dialog = app.dialog()
    app.change("Vic Viewer", "Set access")
    expect(dialog).to_contain_text("Their access comes from the identity provider.")
    dialog.get_by_label("Role").select_option("operator")
    dialog.get_by_label("Devices").select_option("Only devices in some groups")
    groups = dialog.get_by_role("group", name="Groups")
    dialog.get_by_role("checkbox", name="lab").check()
    dialog.get_by_label("Search groups").fill("nor")
    expect(groups.get_by_role("checkbox")).to_have_count(2)
    dialog.get_by_role("checkbox", name="north").check()
    expect(groups).to_contain_text("2 chosen")
    app.check("person-access")
    app.confirm("Save")

    expect(app.row("Vic Viewer")).to_contain_text("operatorlab, northEvery flagIoF")
    by, detail = app.logged("set_person_access")
    assert (by, detail["role"], detail["groups"]) == ("Ada Admin", "operator", ["lab", "north"])
    # A project's admin makes nobody an install admin.
    app.button("Actions for Vic Viewer").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Set access"])


@pytest.mark.changes("PUT /v1/people/{id}/install-admin")
def test_an_install_admin_makes_people_and_keys_manage_the_install(app, staffed):
    def last():
        entry = staffed.api("GET", "/v1/install/change-log")["entries"][-1]
        return entry["by"], entry["action"], entry["detail"]

    sign_in(app)
    app.install_admin(ADMIN)
    app.change("Vic Viewer", "Make install admin")
    app.check("install-admin")
    app.confirm("Make install admin")
    expect(app.row("Vic Viewer")).to_contain_text("Install admin")
    vic = app.id_of(VIEWER)
    by, action, detail = last()
    assert (by, action, detail["id"], detail["install_admin"]) == ("Ada Admin", "set_install_admin", vic, True)

    # Their role is not set in a project.
    app.button("Actions for Vic Viewer").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Remove install admin"])
    app.page.get_by_role("menuitem").click()
    app.confirm("Remove")
    expect(app.row("Vic Viewer")).to_contain_text("viewer")
    assert (last()[2]["id"], last()[2]["install_admin"]) == (vic, False)

    app.button("Create").click()
    app.dialog().get_by_label("Name").fill("root")
    app.dialog().get_by_label("Kind").select_option("Install admin")
    app.dialog().get_by_role("button", name="Create").click()
    made = app.page.get_by_role("dialog", name="Key root")
    key = made.get_by_label("Value").input_value()
    assert staffed.api("GET", "/v1/projects", key=key)["projects"]
    made.get_by_role("button", name="Done").click()
    assert (last()[1], last()[2]["name"]) == ("create_key", "root")
    expect(app.row("root")).to_contain_text("Install admin")
    app.check("managed")
    app.change("root", "Revoke")
    app.confirm("Revoke")
    expect(app.row("root")).to_have_count(0)
    assert last()[1] == "revoke_key"


def test_a_limited_person_gives_no_more_than_they_have(app, staffed):
    staffed.api("POST", "/v1/roles", {"name": "lead", "permissions": ["devices.read", "change-log.read", "keys.manage", "people.manage"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "lead", "groups": ["lab"], "own_flags": True})
    app.open("access")
    app.listed("Access", "Keys")
    # The others reach further than they do.
    expect(names(app, "People")).to_have_text(["Vic Viewer"])
    expect(app.page.get_by_role("main")).to_contain_text("No keys yet.")

    app.button("Create").click()
    dialog = app.dialog()
    expect(dialog.get_by_label("Kind")).to_have_count(0)
    expect(dialog.get_by_label("Role").get_by_role("option")).to_have_text(["Choose a role", "viewer", "lead"])
    expect(dialog.get_by_label("Devices").get_by_role("option")).to_have_text(["Only devices in some groups"])
    expect(dialog.get_by_label("Flags").get_by_role("option")).to_have_text(["Only flags owned directly or through a team"])
    expect(dialog.get_by_role("checkbox")).to_have_count(1)
    dialog.get_by_label("Name").fill("lab-script")
    dialog.get_by_label("Role").select_option("viewer")
    dialog.get_by_role("checkbox", name="lab").check()
    app.check("limited-create")
    dialog.get_by_role("button", name="Create").click()
    app.page.get_by_role("dialog", name="Key lab-script").get_by_role("button", name="Done").click()
    expect(app.row("lab-script")).to_contain_text("viewerlabOwn flags only")
    assert app.logged("create_key")[0] == "Vic Viewer"


def test_a_person_who_cannot_see_groups_names_them(app, staffed):
    staffed.api("POST", "/v1/roles", {"name": "clerk", "permissions": ["keys.manage"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "clerk", "groups": None, "own_flags": False})
    app.open("access")
    app.listed("Access", "Keys")
    expect(app.page.get_by_role("table", name="People")).to_have_count(0)
    app.change("ci-script", "Set access")
    app.dialog().get_by_label("Role").select_option("clerk")
    app.dialog().get_by_label("Devices").select_option("Only devices in some groups")
    app.dialog().get_by_label("Groups, one a line").fill("lab\nnorth\n")
    app.confirm("Save")
    expect(app.row("ci-script")).to_contain_text("clerklab, north")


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


def test_a_role_a_person_may_not_give_is_refused_before_they_save(app, staffed):
    staffed.api("POST", "/v1/roles", {"name": "clerk", "permissions": ["keys.manage", "devices.read"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "clerk", "groups": None, "own_flags": False})
    app.open("access")
    app.listed("Access", "Keys")
    app.change("ci-script", "Set access")
    dialog = app.dialog()
    dialog.get_by_label("Flags").select_option("Only flags owned directly or through a team")
    expect(dialog.get_by_role("alert")).to_contain_text("You can't give the role operator")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("Role").select_option("clerk")
    expect(dialog.get_by_role("alert")).to_have_count(0)
    app.confirm("Save")
    expect(app.row("ci-script")).to_contain_text("clerk")


def test_access_changed_while_it_is_edited_is_said(app, staffed):
    sign_in(app)
    app.change("Vic Viewer", "Set access")
    dialog = app.dialog()
    dialog.get_by_label("Role").select_option("operator")
    expect(dialog).not_to_contain_text("changed since")
    access = {"role": "viewer", "groups": ["lab"], "own_flags": False}
    staffed.api("PUT", f"/v1/people/{app.id_of(VIEWER)}/access", access)
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
