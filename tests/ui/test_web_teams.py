"""The teams page of the web application (design/ui.md, "Pages"; design/roles.md)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN, VIEWER


def sign_in(app, **options):
    app.sign_in(path="teams", heading="Teams", **options)


@pytest.mark.changes("POST /v1/teams", "PUT /v1/teams/{id}", "PUT /v1/teams/{id}/members", "DELETE /v1/teams/{id}")
def test_a_team_is_made_filled_linked_and_deleted(app, seeded):
    # Vic joins the team of a provider group by signing in.
    linked = seeded.api("POST", "/v1/teams", {"name": "watchers", "provider_group": "iof-viewers"})["id"]
    app.sign_in(VIEWER)
    app.settings()
    app.page.get_by_role("menuitem", name="Sign out").click()
    app.heading("Sign in")
    sign_in(app)
    expect(app.row("watchers")).to_contain_text("iof-viewersVic Viewer from the provider")

    dialog = app.dialog()
    app.button("Create").click()
    app.watch.expect_refusal(f"{seeded.url}/api/v1/teams", 409)
    dialog.get_by_label("Name").fill("watchers")
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already exists")
    dialog.get_by_label("Name").fill("firmware")
    app.check("create")
    app.confirm("Create")
    expect(app.row("firmware")).to_contain_text("—Nobody yet")
    assert app.logged("create_team")[0] == "Ada Admin"
    team = app.logged("create_team")[1]["id"]

    app.change("firmware", "Set members")
    dialog.get_by_label("Search people").fill("ada")
    dialog.get_by_role("checkbox", name="Ada Admin").check()
    dialog.get_by_label("Search people").fill("")
    dialog.get_by_role("checkbox", name="Vic Viewer").check()
    # A connector key has no role, so it is not offered.
    expect(dialog.get_by_role("group", name="Keys").get_by_role("checkbox")).to_have_count(1)
    dialog.get_by_role("checkbox", name="ci-script").check()
    expect(dialog).to_contain_text("This adds 3.")
    app.check("members")
    app.confirm("Save")
    expect(app.row("firmware")).to_contain_text("ci-script key")
    by, detail = app.logged("set_team_members")
    assert (by, detail["id"], len(detail["members"])) == ("Ada Admin", team, 3)
    app.check("teams")

    app.change("firmware", "Set members")
    dialog.get_by_role("checkbox", name="Vic Viewer").uncheck()
    expect(dialog).to_contain_text("This removes 1.")
    app.confirm("Save")
    expect(app.row("firmware")).not_to_contain_text("Vic Viewer")

    app.change("firmware", "Edit")
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Provider group").fill("radio-devs")
    app.confirm("Save")
    expect(app.row("radio")).to_contain_text("radio-devsAda Admin")
    detail = app.logged("edit_team")[1]
    assert (detail["name"], detail["provider_group"]) == ("radio", "radio-devs")

    # Who the provider group gave leaves with the link.
    app.change("watchers", "Edit")
    dialog.get_by_label("Provider group").fill("")
    expect(dialog).to_contain_text("Vic Viewer leaves the team at once")
    app.check("unlink")
    app.confirm("Save")
    expect(app.row("watchers")).to_contain_text("Nobody yet")
    assert app.logged("edit_team")[1] == {"id": linked, "name": "watchers", "provider_group": None}

    seeded.api("DELETE", "/v1/flags/new-ui/owners/key/1")
    seeded.api("PUT", f"/v1/flags/new-ui/owners/team/{team}")
    app.change("radio", "Delete")
    app.watch.expect_refusal(f"{seeded.url}/api/v1/teams/{team}", 409)
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("is the only owner of the flags")
    app.check("delete-refused")
    seeded.api("DELETE", f"/v1/flags/new-ui/owners/team/{team}")
    app.confirm("Delete")
    expect(app.row("radio")).to_have_count(0)
    expect(app.page.get_by_role("region", name="Table")).to_be_focused()
    assert app.logged("delete_team")[1]["id"] == team


def test_a_person_who_may_list_nobody_names_members_by_id(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "clerk", "permissions": ["teams.manage"]})
    team = seeded.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    app.sign_in(VIEWER)
    vic = app.id_of(VIEWER)
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "key", "id": 1}]})
    app.limit(VIEWER, {"role": "clerk", "groups": None, "own_flags": False})
    app.open("teams")
    app.heading("Teams")
    app.change("firmware", "Set members")
    expect(app.dialog().get_by_role("checkbox")).to_have_count(1)
    people = app.dialog().get_by_label("People to add, by ID")
    people.fill("vic")
    expect(app.dialog().get_by_role("button", name="Save")).to_be_disabled()
    people.fill(str(vic))
    app.check("by-id")
    app.confirm("Save")
    expect(app.row("firmware")).to_contain_text("Vic Viewer")
    assert app.logged("set_team_members")[0] == "Vic Viewer"


def test_another_persons_change_to_a_team_is_shown_and_not_undone(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware", "provider_group": "fw-devs"})["id"]
    sign_in(app)
    dialog = app.dialog()
    expect(app.row("firmware")).to_contain_text("Nobody yet")
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "key", "id": 1}]})
    expect(app.row("firmware")).to_contain_text("seed key", timeout=15_000)

    app.change("firmware", "Set members")
    expect(dialog.get_by_role("checkbox", name="seed")).to_be_checked()
    dialog.get_by_role("checkbox", name="Ada Admin").check()
    expect(dialog).not_to_contain_text("changed since")
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": []})
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
    app.check("changed-meanwhile")
    dialog.get_by_role("button", name="Cancel").click()


def test_a_rename_leaves_the_link_another_person_set(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware", "provider_group": "old-devs"})["id"]
    sign_in(app)
    dialog = app.dialog()
    app.change("firmware", "Edit")
    dialog.get_by_label("Name").fill("radio")
    seeded.api("PUT", f"/v1/teams/{team}", {"name": "firmware", "provider_group": "new-devs"})
    app.confirm("Save")
    expect(app.row("radio")).to_contain_text("new-devs")


def test_no_teams_and_a_viewer(app, seeded):
    sign_in(app, person=VIEWER)
    expect(app.page.get_by_role("main")).to_contain_text("No teams yet.")
    expect(app.button("Create")).to_have_count(0)
    app.check("no-teams")

    team = seeded.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    keys = [seeded.api("POST", "/v1/keys", {"name": f"ci-{n:02}", "kind": "operator", "role": "viewer"})["id"] for n in range(14)]
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "key", "id": key} for key in keys]})
    app.settle()
    app.page.reload()
    expect(app.row("firmware").get_by_text("ci-13")).to_be_hidden()
    app.row("firmware").get_by_text("2 more").click()
    expect(app.row("firmware").get_by_text("ci-13")).to_be_visible()
    expect(app.button("Actions for firmware")).to_have_count(0)
