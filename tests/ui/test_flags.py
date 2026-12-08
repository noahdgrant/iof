"""The flags page: create a flag, set it, kill it and lift the kill."""
from playwright.sync_api import expect

from conftest import VIEWER


def test_flags(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.shot("flags")

    new = page.locator("form").filter(has=page.get_by_label("description", exact=True))
    new.get_by_label("name", exact=True).fill("dark-mode")
    new.get_by_label("description", exact=True).fill("Dim the display at night")
    new.get_by_role("button", name="Review").click()
    ui.confirm("create", "Create the flag dark-mode.")
    cells = ui.row("dark-mode").get_by_role("cell")
    killed, all_devices, groups, owners = (cells.nth(index) for index in (1, 2, 3, 6))
    expect(all_devices).to_have_text("—")
    expect(owners).to_contain_text("person Ada Admin")
    ui.shot("created")

    setting = ui.row("dark-mode").locator("form").filter(has=page.get_by_label("Setting"))
    setting.get_by_label("Setting").select_option("on")
    setting.get_by_role("button", name="Review").click()
    ui.confirm("set-all", "Set dark-mode on for all devices.", "It reaches 2 devices")
    expect(all_devices).to_have_text("on")
    ui.shot("set-all")

    setting.get_by_label("Setting").select_option("off")
    setting.get_by_label("Level").select_option("group")
    setting.get_by_label("Group or device").fill("lab")
    setting.get_by_role("button", name="Review").click()
    ui.confirm("set-group", "Set dark-mode off for the group lab.", "It reaches 1 device")
    expect(groups).to_have_text("lab: off")
    ui.shot("set-group")

    ui.row("dark-mode").get_by_role("button", name="Kill").click()
    ui.confirm("kill", "Kill dark-mode: off on every device", "It reaches 2 devices")
    expect(killed).to_contain_text("killed by Ada Admin at")
    ui.shot("killed")

    ui.row("dark-mode").get_by_role("button", name="Lift the kill").click()
    ui.confirm("lift", "Lift the kill on dark-mode.")
    expect(killed).to_have_text("no")
    expect(all_devices).to_have_text("—")
    ui.shot("kill-lifted")


def test_a_viewer_is_offered_no_change(ui, seeded):
    ui.sign_in(VIEWER)
    expect(ui.row("new-ui")).to_be_visible()
    expect(ui.page.get_by_role("main").get_by_role("button")).to_have_count(0)
    ui.shot("viewer-flags")
