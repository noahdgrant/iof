"""The teams page and a team's page of the web application (design/ui.md, "Pages"; design/roles.md)."""
import pytest
from playwright.sync_api import expect

from people import ADMIN, EDITOR, VIEWER


def sign_in(app, **options):
    app.sign_in(path="teams", heading="Teams", **options)


def chosen(dialog, kind):
    """The chips of the people or keys chosen in the dialog's form."""
    return dialog.get_by_role("list", name=f"{kind} chosen").get_by_role("listitem")


@pytest.mark.changes("POST /v1/teams", "PUT /v1/teams/{id}", "PUT /v1/teams/{id}/members", "DELETE /v1/teams/{id}")
def test_a_team_is_made_opened_edited_and_deleted(app, seeded):
    # Vic joins the team of a provider group by signing in.
    linked = seeded.api("POST", "/v1/teams", {"name": "watchers", "provider_group": "iof-viewers"})["id"]
    app.sign_in(VIEWER)
    app.settings()
    app.page.get_by_role("menuitem", name="Sign out").click()
    app.heading("Sign in")
    sign_in(app)
    expect(app.row("watchers")).to_contain_text("iof-viewersVic Viewer from the provider")
    # A row has no menu of changes: its page has them.
    expect(app.page.get_by_role("button", name="Actions for watchers")).to_have_count(0)

    dialog = app.dialog()
    app.button("Create").click()
    app.watch.expect_refusal(f"{seeded.url}/api/v1/teams", 409)
    dialog.get_by_label("Name").fill("watchers")
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already exists")
    dialog.get_by_label("Name").fill("firmware")
    # A new team has no members to choose yet.
    expect(dialog.get_by_label("Search people")).to_have_count(0)
    app.check("create")
    app.confirm("Create")
    expect(app.row("firmware")).to_contain_text("—Nobody yet")
    assert app.logged("create_team")[0] == "Ada Admin"
    team = app.logged("create_team")[1]["id"]

    app.open_row("firmware")
    expect(app.page.get_by_role("main")).to_contain_text("Nobody yet")
    app.check("team-page")

    # Its name, provider group and members are set in one dialog.
    app.button("Edit").click()
    expect(dialog.get_by_label("Name")).to_have_value("firmware")
    dialog.get_by_label("Search people").fill("ada")
    dialog.get_by_role("button", name="Add Ada Admin").click()
    dialog.get_by_label("Search people").fill("")
    dialog.get_by_role("button", name="Add Vic Viewer").click()
    # A connector key has no role, so it is not offered.
    expect(dialog.get_by_role("list", name="Keys found").get_by_role("listitem")).to_have_count(1)
    dialog.get_by_role("button", name="Add ci-script").click()
    expect(chosen(dialog, "People")).to_have_text(["Ada Admin", "Vic Viewer"])
    expect(chosen(dialog, "Keys")).to_have_text(["ci-script"])
    expect(dialog).to_contain_text("Members: adds 3.")
    dialog.get_by_role("button", name="Remove Vic Viewer").click()
    expect(chosen(dialog, "People")).to_have_text(["Ada Admin"])
    expect(dialog).to_contain_text("Members: adds 2.")
    dialog.get_by_label("Search people").fill("")
    dialog.get_by_role("button", name="Add Vic Viewer").click()
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Provider group").fill("radio-devs")
    app.check("edit")
    app.confirm("Save")
    # What the page shows is read again, and the team's heading follows the name.
    app.heading("radio")
    expect(app.page.get_by_role("main")).to_contain_text("radio-devs")
    expect(app.page.get_by_role("main")).to_contain_text("ci-script key")
    detail = app.logged("edit_team")[1]
    assert (detail["name"], detail["provider_group"]) == ("radio", "radio-devs")
    by, detail = app.logged("set_team_members")
    assert (by, detail["id"], len(detail["members"])) == ("Ada Admin", team, 3)

    # Taking one off the members is said before it is made.
    app.button("Edit").click()
    dialog.get_by_role("button", name="Remove Vic Viewer").click()
    expect(dialog).to_contain_text("Members: removes 1.")
    app.confirm("Save")
    expect(app.page.get_by_role("main")).not_to_contain_text("Vic Viewer")
    assert len(app.logged("set_team_members")[1]["members"]) == 2

    # Who the provider group gave leaves with the link.
    app.open("teams")
    app.heading("Teams")
    app.open_row("watchers")
    app.button("Edit").click()
    dialog.get_by_label("Provider group").fill("")
    expect(dialog).to_contain_text("Vic Viewer leaves the team at once")
    app.check("unlink")
    app.confirm("Save")
    expect(app.page.get_by_role("main")).to_contain_text("Nobody yet")
    assert app.logged("edit_team")[1] == {"id": linked, "name": "watchers", "provider_group": None}

    seeded.api("DELETE", "/v1/flags/new-ui/owners/key/1")
    seeded.api("PUT", f"/v1/flags/new-ui/owners/team/{team}")
    app.open("teams")
    app.open_row("radio")
    app.button("Delete").click()
    app.watch.expect_refusal(f"{seeded.url}/api/v1/teams/{team}", 409)
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("is the only owner of the flags")
    app.check("delete-refused")
    seeded.api("DELETE", f"/v1/flags/new-ui/owners/team/{team}")
    app.confirm("Delete")
    # Its page is gone with it, so the list takes its place.
    app.heading("Teams")
    expect(app.row("radio")).to_have_count(0)
    assert app.logged("delete_team")[1]["id"] == team


def test_a_large_team_is_edited_without_a_long_list(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    keys = [seeded.api("POST", "/v1/keys", {"name": f"ci-{n:02}", "kind": "operator", "role": "viewer"})["id"] for n in range(30)]
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "key", "id": key} for key in keys]})
    sign_in(app)
    app.open_row("firmware")
    app.button("Edit").click()
    dialog = app.dialog()
    expect(chosen(dialog, "Keys")).to_have_count(30)
    # The chosen are not offered again, and the dialog stays inside the window.
    expect(dialog.get_by_role("list", name="Keys found").get_by_role("listitem")).to_have_count(0)
    assert dialog.bounding_box()["height"] < app.page.viewport_size["height"]
    app.check("large-team")
    dialog.get_by_label("Search keys").fill("ci-29")
    expect(dialog).to_contain_text("None match.")
    dialog.get_by_role("button", name="Remove ci-29").click()
    expect(dialog.get_by_role("button", name="Add ci-29")).to_be_visible()
    expect(dialog).to_contain_text("Members: removes 1.")
    dialog.get_by_role("button", name="Cancel").click()


def test_people_are_added_and_removed_with_the_keyboard_alone(app, seeded):
    seeded.api("POST", "/v1/teams", {"name": "firmware"})
    # Vic and Meg sign in, so that there are three people to add.
    for person in [VIEWER, EDITOR]:
        app.sign_in(person)
        app.settings()
        app.page.get_by_role("menuitem", name="Sign out").click()
        app.heading("Sign in")
    sign_in(app)
    app.open_row("firmware")
    app.button("Edit").click()
    dialog = app.dialog()
    keyboard = app.page.keyboard
    search = dialog.get_by_label("Search people")
    search.focus()

    # Adding one takes its button away, and the focus goes back to the search.
    for typed, name in [("ada", "Ada Admin"), ("meg", "Meg Editor"), ("vic", "Vic Viewer")]:
        keyboard.press("Control+A")
        keyboard.type(typed)
        expect(dialog.get_by_role("list", name="People found").get_by_role("listitem")).to_have_count(1)
        keyboard.press("Tab")
        expect(dialog.get_by_role("button", name=f"Add {name}")).to_be_focused()
        keyboard.press("Enter")
        expect(search).to_be_focused()
    expect(chosen(dialog, "People")).to_have_text(["Ada Admin", "Meg Editor", "Vic Viewer"])
    expect(dialog).to_contain_text("Members: adds 3.")
    app.check("keyboard-members")

    # Removing one moves the focus to the chip now in its place, or to the one before it
    # when it was the last, and to the search when none is left.
    keyboard.press("Shift+Tab")
    expect(dialog.get_by_role("button", name="Remove Vic Viewer")).to_be_focused()
    keyboard.press("Shift+Tab")
    expect(dialog.get_by_role("button", name="Remove Meg Editor")).to_be_focused()
    keyboard.press("Enter")
    expect(chosen(dialog, "People")).to_have_text(["Ada Admin", "Vic Viewer"])
    expect(dialog.get_by_role("button", name="Remove Vic Viewer")).to_be_focused()
    keyboard.press("Enter")
    expect(dialog.get_by_role("button", name="Remove Ada Admin")).to_be_focused()
    keyboard.press("Enter")
    expect(search).to_be_focused()
    expect(chosen(dialog, "People")).to_have_count(0)
    dialog.get_by_role("button", name="Cancel").click()


def test_a_rename_whose_members_are_refused_says_so_and_is_saved_again(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    sign_in(app)
    app.open_row("firmware")
    app.button("Edit").click()
    dialog = app.dialog()
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Search people").fill("ada")
    dialog.get_by_role("button", name="Add Ada Admin").click()

    # The members are refused twice, each time after a rename is made.
    members = f"{seeded.url}/api/v1/teams/{team}/members"
    left = [2]

    def refuse_once(route):
        if left[0]:
            left[0] -= 1
            route.fulfill(status=503, json={"error": "the server is busy"})
        else:
            route.continue_()

    app.watch.expect_refusal(members, 503)
    app.page.route(f"{members}*", refuse_once)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_have_text("Renamed, but the members were not saved: the server is busy")
    # The rename is read again, and is the dialog's own, no change of another's to warn of.
    app.settle()
    expect(dialog).not_to_contain_text("changed since")
    app.check("members-refused")

    # Renamed again, both names are the dialog's own.
    dialog.get_by_label("Name").fill("radio-2")
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_have_text("Renamed, but the members were not saved: the server is busy")
    app.settle()
    expect(dialog).not_to_contain_text("changed since")

    app.confirm("Save")
    app.heading("radio-2")
    expect(app.page.get_by_role("main")).to_contain_text("Ada Admin")
    entries = seeded.api("GET", "/v1/change-log?action=edit_team")["entries"]
    assert len(entries) == 2, entries
    assert app.logged("set_team_members")[1]["id"] == team


def test_a_rename_undone_after_its_members_are_refused_is_saved(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware"})["id"]
    sign_in(app)
    app.open_row("firmware")
    app.button("Edit").click()
    dialog = app.dialog()
    dialog.get_by_label("Name").fill("radio")
    dialog.get_by_label("Search people").fill("ada")
    dialog.get_by_role("button", name="Add Ada Admin").click()
    members = f"{seeded.url}/api/v1/teams/{team}/members"
    app.watch.expect_refusal(members, 503)
    app.page.route(f"{members}*", lambda route: route.fulfill(status=503, json={"error": "the server is busy"}))
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_contain_text("Renamed, but the members were not saved")
    app.page.unroute(f"{members}*")

    # The name the team had is sent again, though it is the one the dialog opened with.
    dialog.get_by_label("Name").fill("firmware")
    app.confirm("Save")
    app.heading("firmware")
    expect(app.page.get_by_role("main")).to_contain_text("Ada Admin")
    assert app.logged("edit_team")[1]["name"] == "firmware"


def test_another_persons_change_to_a_team_is_shown_and_not_undone(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware", "provider_group": "fw-devs"})["id"]
    sign_in(app)
    dialog = app.dialog()
    app.open_row("firmware")
    expect(app.page.get_by_role("main")).to_contain_text("Nobody yet")
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": [{"kind": "key", "id": 1}]})
    expect(app.page.get_by_role("main")).to_contain_text("seed key", timeout=15_000)

    app.button("Edit").click()
    expect(chosen(dialog, "Keys")).to_have_text(["seed"])
    dialog.get_by_role("button", name="Add Ada Admin").click()
    expect(dialog).not_to_contain_text("changed since")
    seeded.api("PUT", f"/v1/teams/{team}/members", {"members": []})
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
    app.check("changed-meanwhile")
    dialog.get_by_role("button", name="Cancel").click()


def test_a_rename_leaves_the_link_another_person_set(app, seeded):
    team = seeded.api("POST", "/v1/teams", {"name": "firmware", "provider_group": "old-devs"})["id"]
    sign_in(app)
    dialog = app.dialog()
    app.open_row("firmware")
    app.button("Edit").click()
    dialog.get_by_label("Name").fill("radio")
    seeded.api("PUT", f"/v1/teams/{team}", {"name": "firmware", "provider_group": "new-devs"})
    app.confirm("Save")
    app.heading("radio")
    expect(app.page.get_by_role("main")).to_contain_text("new-devs")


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

    # A viewer reads the page of a team, and is offered no change to it.
    app.open_row("firmware")
    expect(app.page.get_by_role("main")).to_contain_text("ci-13")
    expect(app.button("Edit")).to_have_count(0)
    expect(app.button("Delete")).to_have_count(0)
    app.check("viewer-team")


def test_a_team_the_project_does_not_have_says_so(app, seeded):
    app.sign_in(path="teams/99", heading="Team 99")
    expect(app.page.get_by_role("main")).to_contain_text("This project has no team 99.")
