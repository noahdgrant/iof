"""The devices page and a device's page of the web application (design/ui.md, "Pages")."""
import re
import urllib.parse

import pytest
from playwright.sync_api import expect

from people import EDITOR, VIEWER
from server import CONFIRMED, OFF, ON_TRIAL, REVERTED


def sign_in(app, path="devices", **options):
    app.sign_in(path=path, heading="Devices", **options)


def fact(app, name):
    """What a device's page says under `name`."""
    return app.page.locator(f"dt:text-is('{name}') + dd")


def open_device(app, name):
    app.page.get_by_role("link", name=name, exact=True).click()
    app.heading(name)
    app.settle()


def test_the_list_shows_each_devices_health_and_versions(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "oslo"}})
    seeded.check_in("sensor-3", ["new-ui"], {}, firmware="1.5.0", hardware="rev-c")
    seeded.check_in("sensor-3", ["new-ui"], {}, firmware="1.5.0", hardware="rev-c", refuses=True)

    sign_in(app)

    expect(app.names()).to_have_text(["sensor-1", "sensor-2", "sensor-3"])
    expect(app.row("sensor-1")).to_contain_text("Reverted")
    expect(app.row("sensor-1")).to_contain_text("fast-boot")
    expect(app.row("sensor-2")).to_contain_text("Healthy")
    expect(app.row("sensor-2")).to_contain_text("site=oslo")
    expect(app.row("sensor-2")).to_contain_text("1.4.0")
    expect(app.row("sensor-2")).to_contain_text("rev-b")
    expect(app.row("sensor-2")).to_contain_text("just now")
    expect(app.row("sensor-3")).to_contain_text("Refused")
    expect(app.row("sensor-3")).to_contain_text("no key it holds matches the signature")
    expect(app.shown()).to_have_text("3 of 3 devices")
    app.check("devices")


def test_the_list_is_searched_filtered_and_sorted(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "oslo"}})
    seeded.check_in("pump-1", [], {}, firmware="2.0.0", hardware="rev-c")
    sign_in(app)
    page = app.page
    everything = ["pump-1", "sensor-1", "sensor-2"]
    expect(app.names()).to_have_text(everything)

    page.get_by_label("Search").fill("pump")
    expect(app.names()).to_have_text(["pump-1"])
    page.get_by_label("Search").fill("")
    expect(app.names()).to_have_text(everything)

    page.get_by_label("Health").select_option("reverted")
    expect(app.names()).to_have_text(["sensor-1"])
    page.get_by_label("Health").select_option("refused")
    expect(page.get_by_role("main")).to_contain_text("No devices match.")
    app.check("no-match")
    app.button("Clear the filters").click()
    expect(app.names()).to_have_text(everything)

    # A version is typed, or picked from the list, and a device has any of several.
    firmware = page.get_by_label("Firmware", exact=True)
    firmware.fill("2.0.0")
    firmware.press("Enter")
    expect(app.names()).to_have_text(["pump-1"])
    expect(firmware).to_have_value("")
    # The versions seen before the filter are still suggested, and the one asked for is not.
    firmware.click()
    suggested = page.get_by_role("listbox", name="Suggestions").get_by_role("option")
    expect(suggested).to_have_text(["1.4.0"])
    suggested.click()
    expect(app.names()).to_have_text(everything)
    expect(page).to_have_url(re.compile(r"firmware=2\.0\.0&firmware=1\.4\.0"))
    app.button("Clear the filter Firmware 1.4.0").click()
    expect(app.names()).to_have_text(["pump-1"])
    app.button("Clear the filter Firmware 2.0.0").click()
    expect(app.names()).to_have_text(everything)
    app.row("pump-1").get_by_role("button", name="rev-c").click()
    expect(app.names()).to_have_text(["pump-1"])
    app.button("Clear the filter Hardware rev-c").click()
    expect(app.names()).to_have_text(everything)

    page.get_by_label("Group", exact=True).fill("lab")
    expect(app.names()).to_have_text(["sensor-1"])
    page.get_by_label("Group", exact=True).fill("")

    app.button("Device").click()
    expect(app.names()).to_have_text(everything[::-1])
    app.button("Last check-in").click()
    expect(app.names()).to_have_text(["sensor-1", "sensor-2", "pump-1"])
    expect(page.get_by_role("columnheader", name="Last check-in")).to_have_attribute("aria-sort", "ascending")


def test_the_list_is_filtered_by_conditions(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier", "choices": ["standard", "vip"]})
    for device, fields in {"sensor-1": {"site": "oslo", "tier": "vip"}, "sensor-2": {"site": "bergen", "tier": "vip"}}.items():
        seeded.api("PUT", f"/v1/devices/{device}/fields", {"fields": fields})
    seeded.check_in("pump-1", [], {}, firmware="2.0.0")
    sign_in(app)
    page = app.page
    row = page.get_by_role("group", name="Condition")
    everything = ["pump-1", "sensor-1", "sensor-2"]
    expect(app.names()).to_have_text(everything)

    app.button("Add condition").click()
    expect(row.get_by_label("Field")).to_be_focused()
    expect(app.button("Apply")).to_be_disabled()
    row.get_by_label("Field").select_option("site")
    expect(row.get_by_label("Test").locator("option")).not_to_contain_text(["is below"])
    row.get_by_label("Test").select_option("is not")
    row.get_by_label("Value").fill("oslo")
    app.check("condition")
    row.get_by_label("Value").press("Enter")
    # A device with no site meets no condition on it.
    expect(app.names()).to_have_text(["sensor-2"])
    expect(row).to_have_count(0)
    expect(app.button("Add condition")).to_be_focused()

    # A field with choices offers them, and each condition must hold.
    app.button("Add condition").click()
    row.get_by_label("Field").select_option("tier")
    row.get_by_label("Value").select_option("standard")
    app.button("Apply").click()
    expect(page.get_by_role("main")).to_contain_text("No devices match.")
    app.button("Clear the filter tier is standard").click()
    expect(app.names()).to_have_text(["sensor-2"])

    # The URL is a link to the same list.
    app.settle()
    page.reload()
    expect(app.names()).to_have_text(["sensor-2"])
    app.button("Clear the filter site is not oslo").click()
    expect(app.names()).to_have_text(everything)

    app.button("Add condition").click()
    row.get_by_label("Field").select_option("Firmware")
    row.get_by_label("Test").select_option("is below")
    row.get_by_label("Value").fill("2")
    app.button("Apply").click()
    expect(app.names()).to_have_text(["sensor-1", "sensor-2"])
    expect(app.button("Clear the filter firmware is below 2")).to_be_visible()
    app.check("conditions")
    page.set_viewport_size({"width": 390, "height": 800})
    app.check("conditions-narrow")


def test_a_condition_is_added_and_cleared_with_the_keyboard(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/devices/sensor-2/fields", {"fields": {"site": "oslo"}})
    sign_in(app)
    keys = app.page.keyboard
    app.button("Add condition").focus()

    keys.press("Enter")
    keys.press("Escape")
    expect(app.page.get_by_role("group", name="Condition")).to_have_count(0)
    expect(app.button("Add condition")).to_be_focused()

    keys.press("Enter")
    keys.type("site")
    keys.press("Tab")
    keys.press("Tab")
    keys.type("oslo")
    keys.press("Enter")
    expect(app.names()).to_have_text(["sensor-2"])
    app.button("Clear the filter site is oslo").focus()
    keys.press("Enter")
    expect(app.names()).to_have_text(["sensor-1", "sensor-2"])
    expect(app.page.get_by_label("Search")).to_be_focused()


def test_a_condition_the_server_refuses_says_why_and_is_cleared(app, seeded):
    sign_in(app)
    app.watch.expect_refusal(f"{app.server.url}/api/v1/devices?limit=50&where=gone%3Doslo", 400)
    app.open("devices?where=gone%3Doslo")

    expect(app.page.get_by_role("alert")).to_have_text('no device field is named "gone"')
    app.button("Clear the filter gone is oslo").click()
    expect(app.names()).to_have_text(["sensor-1", "sensor-2"])


def test_the_list_finds_devices_by_their_last_check_in(app, seeded):
    sign_in(app)
    page = app.page
    everything = ["sensor-1", "sensor-2"]
    since = page.get_by_label("Last check-in", exact=True)
    expect(app.names()).to_have_text(everything)

    since.select_option("Silent for")
    # A side with no duration asks nothing yet.
    expect(app.names()).to_have_text(everything)
    page.get_by_label("Silent for, how many").fill("7")
    page.get_by_label("Silent for, how many").press("Enter")
    expect(page).to_have_url(re.compile("silent_for=7d"))
    expect(page.get_by_role("main")).to_contain_text("No devices match.")
    app.check("silent")

    since.select_option("Seen within")
    expect(page).to_have_url(re.compile("seen_within=7d"))
    expect(page).not_to_have_url(re.compile("silent_for"))
    expect(app.names()).to_have_text(everything)
    page.get_by_label("Seen within, unit").select_option("hours")
    expect(page).to_have_url(re.compile("seen_within=7h"))

    # The URL is a link to the same list, and going back to the one before.
    app.settle()
    page.reload()
    expect(page.get_by_label("Seen within, how many")).to_have_value("7")
    expect(page.get_by_label("Seen within, unit")).to_have_value("h")
    page.go_back()
    expect(page.get_by_label("Seen within, unit")).to_have_value("d")
    page.go_back()
    expect(since).to_have_value("silent_for")
    app.button("Clear the filters").click()
    expect(app.names()).to_have_text(everything)
    expect(since).to_have_value("")
    expect(page).not_to_have_url(re.compile("silent_for"))


def test_only_the_page_shown_is_loaded(app, server):
    for number in range(60):
        server.check_in(f"sensor-{number:02}", [], {})
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    sign_in(app)

    expect(app.names()).to_have_count(50)
    expect(app.shown()).to_have_text("50 of 60 devices")
    app.button("Next").click()
    expect(app.names()).to_have_text([f"sensor-{number}" for number in range(50, 60)])
    app.button("Previous").click()
    expect(app.names()).to_have_count(50)

    lists = [url for url in map(urllib.parse.urlsplit, asked) if url.path == "/api/v1/devices"]
    assert lists, "the page asked for no list"
    for url in lists:
        assert urllib.parse.parse_qs(url.query)["limit"] == ["50"], url.geturl()


def test_an_open_list_and_page_follow_a_devices_reports(app, seeded):
    sign_in(app)
    expect(app.row("sensor-1")).to_contain_text("Reverted")

    seeded.check_in("sensor-1", ["new-ui", "fast-boot"], {"new-ui": CONFIRMED, "fast-boot": OFF}, firmware="1.5.0")

    expect(app.row("sensor-1")).to_contain_text("Healthy", timeout=20_000)
    expect(app.row("sensor-1")).to_contain_text("1.5.0")
    open_device(app, "sensor-1")
    seeded.check_in("sensor-1", ["new-ui", "fast-boot"], {"new-ui": CONFIRMED, "fast-boot": OFF}, firmware="1.6.0")
    expect(fact(app, "Firmware")).to_have_text("1.6.0", timeout=20_000)


def test_a_devices_page_shows_what_it_reported_and_how_each_flag_resolves(app, seeded):
    for name in ["soaked", "elsewhere"]:
        seeded.api("POST", "/v1/flags", {"name": name})
    seeded.api("PUT", "/v1/flags/soaked/settings/devices/sensor-1", {"value": "on"})
    seeded.check_in(
        "sensor-1",
        ["new-ui", "fast-boot", "soaked", "homemade"],
        {"new-ui": ON_TRIAL, "fast-boot": REVERTED, "soaked": CONFIRMED},
        by_condition=["soaked"],
    )
    sign_in(app)

    open_device(app, "sensor-1")

    for name, value in {
        "Firmware": "1.4.0",
        "Hardware": "rev-b",
        "Protocol version": "1.0",
        "Signing keys held": "1",
        "Flag set held": "None",
        "First check-in": "just now",
        "Last check-in": "just now",
        "Full report": "Not requested",
    }.items():
        expect(fact(app, name)).to_have_text(value)
    expect(app.row("new-ui")).to_contain_text("OnThe setting of a group it is in")
    expect(app.row("new-ui")).to_contain_text("On trial")
    expect(app.row("fast-boot")).to_contain_text("OffThe device reverted it")
    expect(app.row("fast-boot")).to_contain_text("RevertedReset")
    expect(app.row("soaked")).to_contain_text("OnIts own setting")
    expect(app.row("soaked")).to_contain_text("ConfirmedBy its condition")
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("a flag IoF does not know: homemade")
    main.get_by_text("1 flag its firmware does not have").click()
    expect(main.get_by_role("link", name="elsewhere")).to_be_visible()
    app.check("device")

    app.page.get_by_role("link", name="new-ui", exact=True).click()
    app.heading("new-ui")


def test_a_devices_page_names_the_field_that_must_be_known_it_has_no_value_for(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier", "must_be_known": True})
    seeded.api("POST", "/v1/groups", {"name": "vip"})
    seeded.api("PUT", "/v1/groups/vip/match", {"match": {"tier": "vip"}})
    seeded.api("PUT", "/v1/flags/new-ui/settings/groups/vip", {"value": "off"})
    sign_in(app)
    open_device(app, "sensor-1")

    main = app.page.get_by_role("main")
    expect(main).to_contain_text("No value for tier, which must be known.")
    expect(main).to_contain_text("It has no value for a field that must be known")
    app.check("missing-field")


def test_a_device_that_refused_its_set_says_why(app, seeded):
    seeded.check_in("sensor-2", ["new-ui"], {"new-ui": CONFIRMED}, refuses=True)
    sign_in(app)

    open_device(app, "sensor-2")

    refusal = re.compile(r"It refused flag set \d+: no key it holds matches the signature\.")
    expect(app.page.get_by_role("main")).to_contain_text(refusal)
    app.check("refused")


@pytest.mark.changes("POST /v1/devices/{id}/report-requests")
def test_a_full_report_is_requested(app, seeded):
    sign_in(app)
    open_device(app, "sensor-1")

    app.button("Request report").click()
    expect(app.dialog()).to_contain_text("Request a full report from sensor-1")
    app.check("report-confirm")
    app.confirm("Request")

    expect(fact(app, "Full report")).to_have_text("Requested, sent at its next check-in")
    expect(app.button("Request report")).to_have_count(0)
    assert app.logged("request_full_report") == ("Ada Admin", {"device": "sensor-1"})


def test_a_change_whose_answer_is_lost_says_it_may_have_been_made(app, seeded):
    sign_in(app)
    open_device(app, "sensor-1")
    request = f"{app.server.url}/api/v1/devices/sensor-1/report-requests"
    app.watch.expect_lost(request)
    app.page.route(request, lambda route: route.abort())

    app.button("Request report").click()
    app.dialog().get_by_role("button", name="Request").click()

    expect(app.dialog().get_by_role("alert")).to_contain_text("the change may have been made")
    app.check("answer-lost")
    app.page.unroute(request)
    app.confirm("Request")
    assert app.logged("request_full_report") == ("Ada Admin", {"device": "sensor-1"})


def test_a_change_is_made_once_while_the_page_is_read_again(app, seeded):
    sign_in(app)
    open_device(app, "sensor-1")
    made, held = [], []
    app.page.on("request", lambda request: request.method == "POST" and made.append(request.url))
    app.button("Request report").click()

    def hold(route):
        # Every reading of the device waits, until none is held any more.
        route.continue_() if held is None else held.append(route)

    app.page.route(f"{app.server.url}/api/v1/devices/sensor-1", hold)
    request = app.dialog().get_by_role("button", name="Request")

    request.click()
    while not held:
        app.page.wait_for_timeout(20)
    app.page.wait_for_timeout(200)
    request.evaluate("button => button.click()")
    app.page.wait_for_timeout(200)

    expect(request).to_be_disabled()
    assert len(made) == 1
    waiting, held = held, None
    for route in waiting:
        route.continue_()
    expect(app.dialog()).to_have_count(0)


@pytest.mark.changes("PUT /v1/devices/{id}/fields")
def test_the_fields_of_a_device_are_set_changed_and_cleared(app, seeded):
    for field in [
        {"name": "site"},
        {"name": "owner"},
        {"name": "channel", "reported": True},
        {"name": "tier", "connector": True, "must_be_known": False},
    ]:
        seeded.api("POST", "/v1/fields", {"on": "device", **field})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"owner": "lab team"}})
    seeded.check_in("sensor-1", ["new-ui", "fast-boot"], {}, fields={"channel": "beta"}, connector_fields={"tier": "vip"})
    sign_in(app)
    open_device(app, "sensor-1")
    expect(app.row("channel")).to_contain_text("The device")
    expect(app.row("tier")).to_contain_text("vipThe connector")

    app.button("Edit").click()
    # What the device reports or the connector gives is not the operator's to change.
    expect(app.dialog().get_by_role("textbox")).to_have_count(2)
    expect(app.dialog().get_by_label("owner")).to_have_value("lab team")
    app.dialog().get_by_label("site").fill("oslo")
    app.check("fields-edit")
    app.confirm("Save")

    expect(app.row("site")).to_contain_text("osloAn operator")
    assert app.logged("set_device_fields") == (
        "Ada Admin",
        {"device": "sensor-1", "fields": {"owner": "lab team", "site": "oslo"}},
    )
    app.check("fields")

    app.button("Edit").click()
    app.dialog().get_by_label("site").fill("")
    app.dialog().get_by_label("owner").fill("field team")
    app.confirm("Save")
    expect(app.row("site")).to_have_count(0)
    expect(app.row("owner")).to_contain_text("field team")
    expect(app.row("channel")).to_contain_text("beta")


@pytest.mark.changes("DELETE /v1/devices/{id}")
def test_a_device_is_removed_from_its_page(app, seeded):
    seeded.api("PUT", "/v1/flags/new-ui/settings/devices/sensor-1", {"value": "off"})
    sign_in(app)
    open_device(app, "sensor-1")

    app.button("Delete").click()
    expect(app.dialog()).to_contain_text("It has its own setting for new-ui")
    expect(app.dialog().get_by_role("button", name="Cancel")).to_be_focused()
    app.check("remove-confirm")
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(app.dialog()).to_have_count(0)
    app.button("Delete").click()
    app.confirm("Delete")

    app.heading("Devices")
    expect(app.names()).to_have_text(["sensor-2"])
    assert app.logged("delete_device") == ("Ada Admin", {"device": "sensor-1"})


def test_a_device_that_never_checked_in_is_removed_by_its_id(app, seeded):
    # An ID is text a person chose, and a URL has to carry it whole.
    odd = "rack 1/unit #2?"
    seeded.api("PUT", "/v1/groups/lab/devices", {"devices": ["sensor-1", odd]})
    sign_in(app)

    app.button("Delete").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/devices/nothing", 404)
    app.dialog().get_by_label("Device ID").fill("nothing")
    app.dialog().get_by_role("button", name="Delete").click()
    expect(app.dialog().get_by_role("alert")).to_have_text('no device has the ID "nothing"')
    app.check("remove-refused")
    app.dialog().get_by_label("Device ID").fill(odd)
    app.confirm("Delete")

    assert app.logged("delete_device") == ("Ada Admin", {"device": odd})
    assert seeded.api("GET", "/v1/groups")["groups"][0]["devices"] == ["sensor-1"]


def test_a_device_with_an_odd_id_has_a_page(app, server):
    odd = "rack 1/unit #2?"
    server.check_in(odd, [], {})
    sign_in(app)

    open_device(app, odd)
    app.page.reload()

    app.heading(odd)
    expect(fact(app, "Firmware")).to_have_text("1.4.0")


def test_an_empty_fleet_and_a_viewer(app, server):
    sign_in(app, person=VIEWER)

    expect(app.page.get_by_role("main")).to_contain_text("No device has checked in yet.")
    expect(app.button("Delete")).to_have_count(0)
    app.check("no-devices")
    server.check_in("sensor-1", [], {})
    app.open("devices/sensor-1")
    app.heading("sensor-1")
    expect(fact(app, "Firmware")).to_have_text("1.4.0")
    for change in ["Request report", "Delete", "Edit"]:
        expect(app.button(change)).to_have_count(0)


def test_an_editor_sees_every_device_and_changes_none(app, seeded):
    app.sign_in(EDITOR)
    app.open("devices")
    app.listed("Devices")
    expect(app.names()).to_have_text(["sensor-1", "sensor-2"])

    open_device(app, "sensor-1")
    # Removing a device, asking for its report and setting its fields are a project admin's.
    for change in ["Request report", "Delete", "Edit"]:
        expect(app.button(change)).to_have_count(0)
    app.check("editor")


@pytest.mark.changes("PUT /v1/devices/{id}/fields")
def test_a_device_field_with_choices_is_set_from_a_list_of_them(app, seeded):
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "tier", "choices": ["standard", "vip"]})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    sign_in(app)
    open_device(app, "sensor-1")

    app.button("Edit").click()
    tier = app.dialog().get_by_label("tier")
    expect(tier.locator("option")).to_have_text(["No value", "standard", "vip"])
    expect(app.dialog().get_by_role("textbox")).to_have_count(1)
    tier.select_option("vip")
    app.check("fields-edit-choices")
    app.confirm("Save")
    expect(app.row("tier")).to_contain_text("vipAn operator")
    assert app.logged("set_device_fields") == ("Ada Admin", {"device": "sensor-1", "fields": {"tier": "vip"}})
