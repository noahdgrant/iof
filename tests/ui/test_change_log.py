"""The change log: it names who made each change, a key or a person."""
from playwright.sync_api import expect


def test_change_log(ui, seeded):
    ui.sign_in()
    ui.row("new-ui").get_by_role("button", name="Kill").click()
    ui.confirm("kill", "Kill new-ui")
    ui.visit("Change log")
    newest = ui.page.locator("tbody tr").first
    expect(newest).to_contain_text("Ada Admin (person)")
    expect(newest).to_contain_text("new-ui")
    expect(ui.page.locator("tbody tr").last).to_contain_text("seed")
    ui.shot("change-log")
