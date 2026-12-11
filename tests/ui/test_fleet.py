"""The groups page, the devices page and a device's page."""
from playwright.sync_api import expect

from server import CONFIRMED


def test_groups(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Groups")
    ui.shot("groups")

    new = page.locator("form").filter(has=page.get_by_label("name", exact=True))
    new.get_by_label("name", exact=True).fill("field")
    new.get_by_role("button", name="Review").click()
    ui.confirm("create", "Make the group field, with no devices yet.")
    cells = ui.row("field").get_by_role("cell")
    expect(cells.nth(1)).to_have_text("0")
    ui.shot("created")

    ui.row("field").get_by_label("device IDs, one a line").fill("sensor-2")
    ui.row("field").get_by_role("button", name="Set devices").click()
    ui.confirm("set-devices", "Set the devices of the group field to: sensor-2.")
    expect(cells.nth(1)).to_have_text("1")
    expect(cells.nth(2)).to_have_text("sensor-2")
    ui.shot("devices-set")


def test_devices(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Devices")
    expect(ui.row("sensor-1")).to_contain_text("fast-boot (reset)")
    expect(ui.row("sensor-2")).to_contain_text("new-ui (confirmed)")
    ui.shot("devices")

    page.get_by_role("link", name="sensor-1").click()
    ui.heading("Device sensor-1")
    facts = page.locator("dl")
    expect(facts).to_contain_text("1.4.0")
    expect(facts.locator("dt:text-is('Full report asked for') + dd")).to_have_text("no")
    ui.shot("device")

    page.get_by_role("button", name="Ask for a full report").click()
    ui.confirm("report-request", "Ask the device sensor-1 for a full report")
    ui.heading("Devices")
    page.get_by_role("link", name="sensor-1").click()
    expect(facts.locator("dt:text-is('Full report asked for') + dd")).to_have_text("yes")
    ui.shot("report-asked-for")

    page.get_by_role("button", name="Remove the device").click()
    ui.confirm("remove", "Remove the device sensor-1")
    ui.heading("Devices")
    expect(ui.row("sensor-2")).to_be_visible()
    expect(ui.row("sensor-1")).to_have_count(0)
    ui.shot("removed")


def test_a_flag_confirmed_by_its_condition(ui, server):
    for name in ("new-ui", "soaked"):
        server.api("POST", "/v1/flags", {"name": name})
    server.check_in(
        "sensor-1",
        ["new-ui", "soaked"],
        {"new-ui": CONFIRMED, "soaked": CONFIRMED},
        by_condition=["soaked"],
    )
    ui.sign_in()
    ui.visit("Devices")
    ui.page.get_by_role("link", name="sensor-1").click()
    ui.heading("Device sensor-1")
    expect(ui.row("soaked")).to_contain_text("confirmed (by its condition)")
    expect(ui.row("new-ui")).to_contain_text("confirmed")
    expect(ui.row("new-ui")).not_to_contain_text("by its condition")
    ui.shot("confirmed-by-condition")
