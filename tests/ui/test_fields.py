"""The fields page, the fields of devices and flags, and a group defined by the fields of
its devices."""
from playwright.sync_api import expect

BOX = "name=value, one a line"
CONDITIONS = "condition, one a line"


def define(ui, on, name):
    """Defines the field `name` on devices or flags, on the fields page."""
    ui.page.get_by_label("On", exact=True).select_option(on)
    ui.page.get_by_label("name", exact=True).fill(name)
    ui.page.get_by_role("button", name="Review").click()
    ui.confirm(f"define-{on}", f"Define the {on} field {name}.")
    ui.heading("Fields")
    expect(ui.row(name)).to_contain_text(on)


def set_device_fields(ui, state, device, text, words):
    ui.visit("Devices")
    ui.page.get_by_role("link", name=device).click()
    ui.heading(f"Device {device}")
    ui.page.get_by_label(BOX).fill(text)
    ui.page.get_by_role("button", name="Set fields").click()
    ui.confirm(state, f"Set the fields of the device {device} to: {words}.")
    ui.heading("Devices")


def set_flag_fields(ui, state, flag, text, words):
    details = ui.row(flag).locator("details").filter(has=ui.page.locator("summary:text-is('Fields')"))
    details.locator("summary").click()
    details.get_by_label(BOX).fill(text)
    details.get_by_role("button", name="Review").click()
    ui.confirm(state, f"Set the fields of the flag {flag} to: {words}.")
    ui.heading("Flags")


def test_fields(ui, seeded):
    ui.sign_in()
    ui.visit("Fields")
    ui.shot("fields")
    define(ui, "device", "site")
    define(ui, "flag", "team")
    ui.shot("defined")

    set_device_fields(ui, "device-fields-set", "sensor-1", "site=oslo", "site=oslo")
    expect(ui.row("sensor-1")).to_contain_text("site=oslo")
    ui.shot("device-fields-set")
    set_device_fields(ui, "device-fields-change", "sensor-1", "site=bergen", "site=bergen")
    expect(ui.row("sensor-1")).to_contain_text("site=bergen")
    ui.shot("device-fields-changed")
    set_device_fields(ui, "device-fields-remove", "sensor-1", "", "none")
    expect(ui.row("sensor-1")).not_to_contain_text("site=")
    ui.shot("device-fields-removed")

    ui.visit("Flags")
    set_flag_fields(ui, "flag-fields-set", "fast-boot", "team=power", "team=power")
    expect(ui.row("fast-boot")).to_contain_text("team=power")
    ui.shot("flag-fields-set")
    set_flag_fields(ui, "flag-fields-change", "fast-boot", "team=radio", "team=radio")
    expect(ui.row("fast-boot")).to_contain_text("team=radio")
    ui.shot("flag-fields-changed")
    set_flag_fields(ui, "flag-fields-remove", "fast-boot", "", "none")
    expect(ui.row("fast-boot")).not_to_contain_text("team=")
    ui.shot("flag-fields-removed")


def test_a_field_group(ui, seeded):
    ui.server.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    ui.server.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo"}})
    ui.server.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "oslo"}})
    ui.server.api("POST", "/v1/groups", {"name": "north"})
    ui.sign_in()
    page = ui.page

    ui.visit("Groups")
    ui.row("north").get_by_label(CONDITIONS).fill("site=oslo")
    ui.row("north").get_by_role("button", name="Set match").click()
    ui.confirm("match", "Define the group north by: site=oslo.")
    ui.heading("Groups")
    # The cell of a group defined by fields holds its match with its name.
    north = page.locator("tbody tr").filter(has_text="north")
    expect(north.get_by_role("cell").nth(0)).to_contain_text("match: site=oslo")
    expect(north.get_by_role("cell").nth(2)).to_have_text("sensor-1, sensor-2")
    ui.shot("members")

    ui.visit("Flags")
    groups = ui.row("fast-boot").get_by_role("cell").nth(3)
    setting = ui.row("fast-boot").locator("form").filter(has=page.get_by_label("Setting"))
    setting.get_by_label("Setting").select_option("on")
    setting.get_by_label("Level").select_option("group")
    setting.get_by_label("Group or device").fill("north")
    setting.get_by_role("button", name="Review").click()
    ui.confirm("set-group", "Set fast-boot on for the group north.", "It reaches 2 devices")
    expect(groups).to_have_text("north: on")
    ui.shot("group-set")

    setting.get_by_label("Setting").select_option("percentage")
    setting.get_by_label("Percentage").fill("50")
    setting.get_by_label("Level").select_option("group")
    setting.get_by_label("Group or device").fill("north")
    setting.get_by_role("button", name="Review").click()
    ui.confirm("percentage-group", "Set fast-boot to 50% for the group north.", "It reaches 2 devices")
    expect(groups).to_have_text("north: 50% (1 of 2 devices in)")
    ui.shot("group-percentage")

    ui.visit("Devices")
    page.get_by_role("link", name="sensor-2").click()
    page.get_by_label(BOX).fill("site=bergen")
    page.get_by_role("button", name="Set fields").click()
    ui.confirm("leave", "Set the fields of the device sensor-2 to: site=bergen.")
    ui.visit("Groups")
    expect(north.get_by_role("cell").nth(2)).to_have_text("sensor-1")
    ui.shot("member-left")


def test_groups_built_with_each_condition(ui, seeded):
    ui.server.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    ui.server.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo"}})
    ui.server.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "bergen"}})
    ui.sign_in()
    page = ui.page

    ui.visit("Fields")
    page.get_by_label("On", exact=True).select_option("device")
    page.get_by_label("name", exact=True).fill("modem")
    page.get_by_label("holds a version (device only)").check()
    page.get_by_role("button", name="Review").click()
    ui.confirm("define-version", "Define the device field modem, which holds a version.")
    ui.heading("Fields")
    expect(page.get_by_role("cell", name="modem version")).to_be_visible()
    ui.shot("version-field")
    ui.server.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo", "modem": "2.0.0-rc.1"}})
    ui.server.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "bergen", "modem": "2.0.0"}})

    # Each group is named for the condition that builds it, with the members it gets.
    groups = [
        ("equals", "site=oslo", "all", "sensor-1"),
        ("not-equals", "site!=oslo", "all", "sensor-2"),
        ("in-list", "site in oslo,bergen", "all", "sensor-1, sensor-2"),
        ("not-in-list", "site not in bergen,tromso", "all", "sensor-1"),
        ("at-least", "modem>=2.0.0", "all", "sensor-2"),
        ("below", "modem<2.0.0", "all", "sensor-1"),
        ("range", "modem range 1.0.0..2.0.0", "all", "sensor-1, sensor-2"),
        ("all-of", "site=oslo\nmodem>=2.0.0", "all", "—"),
        ("any-of", "site=oslo\nmodem>=2.0.0", "any", "sensor-1, sensor-2"),
    ]
    for name, _, _, _ in groups:
        ui.server.api("POST", "/v1/groups", {"name": name})
    for name, conditions, combine, members in groups:
        ui.visit("Groups")
        row = page.locator("tbody tr").filter(has=page.get_by_role("cell", name=name, exact=True))
        row.get_by_label(CONDITIONS).fill(conditions)
        row.get_by_label("Combine").select_option(combine)
        row.get_by_role("button", name="Set match").click()
        lines = conditions.replace("\n", "; ")
        ui.confirm(f"match-{name}", f"Define the group {name} by: {lines}.", f"meet {combine} of these")
        ui.heading("Groups")
        built = page.locator("tbody tr").filter(has_text=f"{name}match")
        words = "match any" if combine == "any" else "match"
        expect(built.get_by_role("cell").nth(0)).to_contain_text(f"{words}: {lines}")
        expect(built.get_by_role("cell").nth(2)).to_have_text(members)
        ui.shot(f"group-{name}")


def test_a_reported_field(ui, seeded):
    ui.server.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    ui.server.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo"}})
    ui.sign_in()
    page = ui.page

    ui.visit("Fields")
    page.get_by_label("On", exact=True).select_option("device")
    page.get_by_label("name", exact=True).fill("channel")
    page.get_by_label("reported by devices (device only)").check()
    ui.shot("define-reported")
    page.get_by_role("button", name="Review").click()
    ui.confirm("define-reported", "Define the device field channel, which devices report.")
    ui.heading("Fields")
    expect(page.get_by_role("cell", name="channel reported by devices")).to_be_visible()
    ui.shot("reported-field")

    ui.server.check_in("sensor-1", ["new-ui", "fast-boot"], {}, fields={"channel": "beta"})
    ui.visit("Devices")
    page.get_by_role("link", name="sensor-1").click()
    ui.heading("Device sensor-1")
    expect(page.get_by_role("main")).to_contain_text("channel=beta from the device, ")
    expect(page.get_by_role("main")).to_contain_text("site=oslo from an operator, ")
    # The form changes only what an operator set.
    expect(page.get_by_label(BOX)).to_have_value("site=oslo")
    ui.shot("sources-and-set-fields-form")
