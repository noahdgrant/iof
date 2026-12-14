"""The roles page of the web application (design/ui.md, "Pages"; design/roles.md)."""
import pytest
from playwright.sync_api import expect

from people import VIEWER


def sign_in(app, **options):
    app.sign_in(path="roles", heading="Roles", **options)


@pytest.mark.changes("POST /v1/roles", "PUT /v1/roles/{name}", "DELETE /v1/roles/{name}")
def test_a_role_is_made_edited_and_deleted(app, seeded):
    sign_in(app)
    expect(app.page.locator("tbody tr")).to_have_count(3)
    expect(app.row("operator")).to_contain_text("Built in")
    expect(app.row("operator")).to_contain_text("Disable and enable flags")
    # A built-in role offers no change.
    expect(app.button("Change operator")).to_have_count(0)
    app.check("roles")

    dialog = app.dialog()
    app.button("Create").click()
    app.watch.expect_refusal(f"{seeded.url}/api/v1/roles", 409)
    dialog.get_by_label("Name").fill("viewer")
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already exists")
    dialog.get_by_label("Name").fill("stopper")
    dialog.get_by_label("Disable and enable flags").check()
    dialog.get_by_label("See devices and groups").check()
    app.check("create")
    app.confirm("Create")
    expect(app.row("stopper")).to_contain_text("See devices and groupsDisable and enable flags")
    assert app.logged("create_role") == ("Ada Admin", {"name": "stopper", "permissions": ["devices.read", "flags.disable"]})

    app.change("stopper", "Edit")
    expect(dialog.get_by_label("Disable and enable flags")).to_be_checked()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_label("See devices and groups").uncheck()
    dialog.get_by_label("Retry a flag").check()
    expect(dialog).to_contain_text("This adds 1 and removes 1, at once for every person and key with the role.")
    app.check("edit")
    app.confirm("Save")
    expect(app.row("stopper")).not_to_contain_text("See devices")
    assert app.logged("set_role") == ("Ada Admin", {"name": "stopper", "permissions": ["flags.disable", "flags.retry"]})

    key = seeded.api("POST", "/v1/keys", {"name": "stop", "kind": "operator", "role": "stopper"})["id"]
    app.change("stopper", "Delete")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.watch.expect_refusal(f"{seeded.url}/api/v1/roles/stopper", 409)
    dialog.get_by_role("button", name="Delete").click()
    expect(dialog.get_by_role("alert")).to_contain_text("is in use by 1 key")
    app.check("delete-refused")
    seeded.api("DELETE", f"/v1/keys/{key}")
    app.confirm("Delete")
    expect(app.row("stopper")).to_have_count(0)
    expect(app.page.get_by_role("region", name="Table")).to_be_focused()
    assert app.logged("delete_role") == ("Ada Admin", {"name": "stopper"})


def test_a_person_gives_a_role_only_what_they_have(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "keeper", "permissions": ["roles.manage", "flags.disable"]})
    seeded.api("POST", "/v1/roles", {"name": "mixed", "permissions": ["flags.disable", "flags.delete"]})
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "keeper", "groups": None, "own_flags": False})
    app.open("roles")
    app.heading("Roles")
    dialog = app.dialog()
    app.button("Create").click()
    expect(dialog.get_by_role("checkbox")).to_have_count(2)
    dialog.get_by_role("button", name="Cancel").click()

    app.change("mixed", "Edit")
    expect(dialog.get_by_role("alert")).to_contain_text("flags.delete")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    app.check("beyond")
    dialog.get_by_label("Close, reopen and delete flags").uncheck()
    app.confirm("Save")
    assert app.logged("set_role") == ("Vic Viewer", {"name": "mixed", "permissions": ["flags.disable"]})


def test_a_viewer_and_a_limited_admin_change_no_role(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "stopper", "permissions": ["flags.disable"]})
    seeded.api("POST", "/v1/roles", {"name": "idle", "permissions": []})
    sign_in(app, person=VIEWER)
    expect(app.row("stopper")).to_contain_text("Disable and enable flags")
    expect(app.row("idle")).to_contain_text("None")
    expect(app.button("Create")).to_have_count(0)
    expect(app.button("Change stopper")).to_have_count(0)
    app.check("viewer")

    for limits in [{"groups": ["lab"], "own_flags": False}, {"groups": None, "own_flags": True}]:
        app.limit(VIEWER, {"role": "admin", **limits})
        expect(app.account()).to_contain_text("(admin")
        expect(app.row("stopper")).to_be_visible()
        expect(app.button("Create")).to_have_count(0)
        expect(app.button("Change stopper")).to_have_count(0)


def test_another_persons_change_to_a_role_is_shown(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "stopper", "permissions": ["flags.disable"]})
    sign_in(app)
    seeded.api("PUT", "/v1/roles/stopper", {"permissions": ["flags.disable", "flags.retry"]})
    expect(app.row("stopper")).to_contain_text("Retry a flag", timeout=15_000)

    app.change("stopper", "Edit")
    app.dialog().get_by_label("See the change log").check()
    expect(app.dialog()).not_to_contain_text("changed since")
    seeded.api("DELETE", "/v1/roles/stopper")
    expect(app.dialog()).to_contain_text("changed since you opened it", timeout=15_000)
    app.dialog().get_by_role("button", name="Cancel").click()
    # Nothing of the row is left, and the table is.
    expect(app.page.get_by_role("region", name="Table")).to_be_focused()
