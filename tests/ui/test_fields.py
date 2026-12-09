"""The fields page, and a group defined by the fields of its devices."""
from playwright.sync_api import expect


def test_fields(ui, seeded):
    ui.server.api("POST", "/v1/groups", {"name": "north"})
    ui.sign_in()
    page = ui.page
    ui.visit("Fields")
    ui.shot("fields")

    page.get_by_label("name", exact=True).fill("site")
    page.get_by_role("button", name="Review").click()
    ui.confirm("define", "Define the device field site.")
    ui.heading("Fields")
    expect(ui.row("site")).to_contain_text("device")
    ui.shot("defined")

    ui.visit("Devices")
    page.get_by_role("link", name="sensor-1").click()
    page.get_by_label("name=value, one a line").fill("site=oslo")
    page.get_by_role("button", name="Set fields").click()
    ui.confirm("device-fields", "Set the fields of the device sensor-1 to: site=oslo.")
    ui.heading("Devices")
    expect(ui.row("sensor-1")).to_contain_text("site=oslo")
    ui.shot("device-fields-set")

    ui.visit("Groups")
    ui.row("north").get_by_label("name=value, one a line").fill("site=oslo")
    ui.row("north").get_by_role("button", name="Set match").click()
    ui.confirm("match", "Define the group north by: site=oslo.")
    ui.heading("Groups")
    # The cell of a group defined by fields holds its match with its name.
    north = page.locator("tbody tr").filter(has_text="north")
    expect(north.get_by_role("cell").nth(0)).to_contain_text("match: site=oslo")
    expect(north.get_by_role("cell").nth(2)).to_have_text("sensor-1")
    ui.shot("matched")
