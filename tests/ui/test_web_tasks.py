"""Real tasks done from start to finish with only what the pages show (design/ui.md, "Tasks"):
each signs in, follows links and presses buttons, types only into the boxes that take free text
and chooses every other value from what the page offers, through no more pages than its
budget. Each is a test marked with its task, and the steps of a task are a function of their
own, so that test_journey.py can show a page put in their way fails the budget."""
import pytest
from playwright.sync_api import expect

from journey import Journey, Task
from server import CONFIRMED, REVERTED, Server
from test_web_standards import hold_old_menu

ACTIONS = "/v1/plugins/rollout-schedules/actions"


@pytest.fixture
def server(tmp_path):
    """A server whose pages read again each second, so a task sees a device's report as a
    person watching the page would, without waiting long."""
    running = Server(tmp_path, refresh_seconds=1)
    yield running
    running.close()


@pytest.fixture
def journey(request, app):
    """The journey of the test's task, held at its end to its budget and its pages."""
    task = request.function.task
    going = Journey.of(app, request.function)
    yield going
    going.held()
    going.went_through(task.through)


def main(journey):
    return journey.page.get_by_role("main")


def reach(journey):
    return journey.page.get_by_role("region", name="Reach")


def freeze(journey, flag, detour=None):
    """A support case names `flag`, which is on for devices by a group's setting: the flag is
    found, its page read, and the flag frozen. `detour` puts steps before the freeze."""
    app = journey.app
    journey.sign_in().at("Flags")
    journey.type("Search", flag)
    expect(app.names()).to_have_text([flag])
    journey.follow(flag, within=main(journey))
    journey.at(flag)
    expect(reach(journey).get_by_role("heading", level=2)).to_have_text("On for 1 group")
    if detour:
        detour(journey)

    journey.press("Freeze", opens=True)
    expect(app.dialog()).to_contain_text("1 device keeps it")
    app.check("freeze")
    journey.confirm("Freeze")

    journey.at(flag)
    expect(main(journey).locator("header").get_by_text("Frozen", exact=True)).to_be_visible()
    expect(reach(journey)).to_contain_text("Frozen by Ada Admin")
    app.check("frozen")
    assert app.logged("freeze_flag") == ("Ada Admin", {"flag": flag, "devices": 1})


@Task("Freeze a flag from a support case", pages=2, through=["/flags", "/flags/{name}"], free_text=["Search"])
@pytest.mark.changes("PUT /v1/flags/{name}/freeze")
def test_freeze_a_flag_from_a_support_case(journey, seeded):
    # The case names new-ui, which is on for sensor-1 by the group lab.
    freeze(journey, "new-ui")


@pytest.fixture
def template_flags(seeded):
    """Four flags made from the template radio, which turns them on for all devices: radio-b
    has its own setting for the group vip-devices, and radio-old is closed."""
    seeded.api("POST", "/v1/groups", {"name": "vip-devices"})
    seeded.api("PUT", "/v1/groups/vip-devices/devices", {"devices": ["sensor-1", "sensor-2"]})
    seeded.api("POST", "/v1/flag-templates", {"name": "radio", "settings": {"all_devices": "on", "groups": {}}})
    for flag in ["radio-a", "radio-b", "radio-c", "radio-old"]:
        seeded.api("POST", "/v1/flags", {"name": flag, "template": "radio"})
    seeded.api("PUT", "/v1/flags/radio-b/settings/groups/vip-devices", {"value": "on"})
    seeded.api("PUT", "/v1/flags/radio-old/state", {"state": "dropped"})
    seeded.check_in("sensor-1", ["radio-a", "radio-b", "radio-c"], {})
    seeded.check_in("sensor-2", ["radio-a"], {})
    return seeded


@Task("Turn a template's flags off for a group", pages=2, through=["/flags", "/flag-templates"])
@pytest.mark.changes("PUT /v1/flag-templates/{name}", "POST /v1/flag-settings")
def test_turn_a_templates_flags_off_for_a_group(journey, template_flags):
    app = journey.app
    journey.sign_in().at("Flags")
    journey.rail("Flag templates")
    journey.at("Flag templates")

    journey.press("radio", opens=True)
    journey.press("Add group")
    journey.choose("Group", "vip-devices")
    journey.choose("Serve", "Off")
    journey.press("Save")
    dialog = app.dialog()
    expect(dialog).to_have_accessible_name("Apply to the flags made from radio")
    said = dialog.get_by_role("list", name="What it does")
    expect(said).to_contain_text("Sets the group vip-devices off on 2 flags: radio-a, radio-c.")
    expect(said).to_contain_text("Skips radio-b: it has its own setting for the group vip-devices, on.")
    expect(dialog).to_contain_text("Turns them off for 3 devices at their next check-in")
    app.check("apply")
    journey.confirm("Apply")

    journey.at("Flag templates")
    expect(app.row("radio")).to_contain_text("Group vip-devices: off")
    app.check("applied")
    assert app.logged("edit_flag_template")[1]["settings"]["groups"] == {"vip-devices": "off"}
    assert app.logged("set_settings")[1]["flags"] == ["radio-a", "radio-c"]
    for flag, setting in [("radio-a", "off"), ("radio-b", "on"), ("radio-c", "off"), ("radio-old", None)]:
        assert template_flags.api("GET", f"/v1/flags/{flag}")["settings"]["groups"].get("vip-devices") == setting, flag


def roll_out_with_a_schedule_template(journey, detour=None):
    """A flag template whose flags roll out by the schedule template standard, a flag made
    from it, and the flag's schedule created from its page, which picks standard by itself.
    `detour` puts steps before the schedule is created."""
    app = journey.app
    journey.sign_in().at("Flags")
    journey.rail("Flag templates")
    journey.at("Flag templates")
    journey.press("Create", opens=True)
    journey.type("Name", "radio-change")
    journey.type("Description", "A change to the radio")
    journey.choose("Schedule template", "standard")
    journey.confirm("Create")
    expect(app.row("radio-change")).to_contain_text("Attachments: Rollout")

    journey.rail("Flags")
    journey.at("Flags")
    journey.press("Create", opens=True)
    journey.type("Name", "radio")
    journey.choose("Template", "radio-change")
    expect(app.dialog()).to_contain_text("Description: A change to the radio")
    journey.confirm("Create")
    journey.follow("radio", within=main(journey))
    journey.at("radio")
    expect(main(journey).get_by_role("region", name="Schedules")).to_contain_text("copies the schedule template standard")
    if detour:
        detour(journey)

    journey.press("Create a schedule", within=reach(journey), opens=True)
    dialog = app.dialog()
    expect(dialog.get_by_label("Flag")).to_have_value("radio")
    expect(dialog.get_by_label("Schedule template")).to_have_value("standard")
    expect(dialog).to_contain_text("The flag's rollout picks this schedule template.")
    expect(dialog).to_contain_text("Steps: 50% for 1 day, then 100%.")
    app.check("create-schedule")
    journey.confirm("Create")

    journey.at("radio")
    expect(reach(journey)).to_contain_text("The schedule standard is at")
    app.check("scheduled")
    held = app.server.api("POST", f"{ACTIONS}/list", {})["schedules"]
    assert [(each["flag"], each["schedule_template"]) for each in held] == [("radio", "standard")]



@pytest.fixture
def schedule_template(schedules_on):
    """The rollout schedules plugin is on, with the schedule template standard, and two devices
    declare the flag radio, which is yet to be created. A schedule template's steps are
    numbers, which a task does not type, so the project has it already."""
    standard = {
        "name": "standard",
        "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}],
        "confirmed_percent": 90,
        "revert_limit": 2,
    }
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", standard)
    for device in ["sensor-1", "sensor-2"]:
        schedules_on.check_in(device, ["radio"], {})
    return schedules_on


@Task("Roll out a template's flags by a schedule template", pages=3, through=["/flags", "/flag-templates", "/flags/{name}"])
@pytest.mark.changes("POST /v1/flag-templates", "POST /v1/flags", "POST /v1/plugins/{name}/actions/{action}")
def test_roll_out_a_templates_flags_by_a_schedule_template(journey, schedule_template):
    roll_out_with_a_schedule_template(journey)


@pytest.fixture
def testers(server):
    """The group testers holds tester-1. The template board-b limits a flag to hardware rev-b.
    Three devices declare the flag radio, which is yet to be created: tester-1 and field-1 on
    rev-b, and old-1 on rev-a, which the limits leave out."""
    server.api("POST", "/v1/groups", {"name": "testers"})
    server.api("PUT", "/v1/groups/testers/devices", {"devices": ["tester-1"]})
    server.api("POST", "/v1/flag-templates", {"name": "board-b", "description": "Board B only", "limits": {"hardware": ["rev-b"]}})
    for device, hardware in [("tester-1", "rev-b"), ("field-1", "rev-b"), ("old-1", "rev-a")]:
        server.check_in(device, ["radio"], {}, hardware=hardware)
    return server


@Task("Ship a flag to testers, retry a revert and roll it out", pages=2, through=["/flags", "/flags/{name}"])
@pytest.mark.changes(
    "POST /v1/flags",
    "PUT /v1/flags/{name}/settings/groups/{group}",
    "POST /v1/flags/{name}/retries",
    "PUT /v1/flags/{name}/settings/all",
)
def test_ship_a_flag_to_testers_retry_a_revert_and_roll_it_out(journey, testers):
    app = journey.app
    journey.sign_in().at("Flags")
    journey.press("Create", opens=True)
    journey.type("Name", "radio")
    journey.choose("Template", "board-b")
    expect(app.dialog()).to_contain_text("rev-b")
    journey.confirm("Create")
    journey.follow("radio", within=main(journey))
    journey.at("radio")
    assert testers.api("GET", "/v1/flags/radio")["limits"]["hardware"] == ["rev-b"]

    journey.press("Turn on for a group", within=reach(journey), opens=True)
    journey.choose("Group", "testers")
    expect(app.dialog()).to_contain_text("1 device")
    journey.confirm("Add group")
    expect(reach(journey).get_by_role("heading", level=2)).to_have_text("On for 1 group")

    # tester-1 is sent the flag on, tries it and reverts it.
    testers.check_in("tester-1", ["radio"], {"radio": REVERTED}, hardware="rev-b")
    reverted = main(journey).locator("ol > li").filter(
        has=journey.page.get_by_role("heading", level=3, name="Devices that reverted it stay off", exact=True)
    )
    expect(reverted.get_by_role("region", name="Why", exact=True).get_by_role("listitem")).to_have_text(["Reset1"])
    app.check("reverted")
    journey.press("Retry on tester-1", within=reverted, opens=True)
    expect(app.dialog()).to_contain_text("Turns it on trial again for 1 device at its next check-in.")
    journey.press("Retry")
    expect(app.dialog().get_by_role("status")).to_have_text("Retried on 1 device.")
    journey.confirm("Close")
    assert app.logged("retry")[1] == {"flag": "radio", "device": "tester-1", "retried": 1}

    # The fix works: tester-1 confirms it, and the flag is widened to every device.
    testers.check_in("tester-1", ["radio"], {"radio": CONFIRMED}, hardware="rev-b")
    expect(reverted).to_contain_text("Not in use")
    journey.press("Turn on for a percentage", within=reach(journey), opens=True)
    journey.press("100%", within=app.dialog().get_by_role("group", name="Common shares"))
    journey.confirm("Set to 100%")
    assert app.logged("set_setting")[1] == {"flag": "radio", "scope": "all", "value": "on"}
    expect(reach(journey).get_by_role("heading", level=2)).to_have_text("On for every device")

    # field-1 is sent it and confirms it; old-1, on rev-a, is left out by the limits.
    testers.check_in("field-1", ["radio"], {"radio": CONFIRMED}, hardware="rev-b")
    testers.check_in("old-1", ["radio"], {}, hardware="rev-a")
    expect(main(journey).locator("header")).to_contain_text("Rolled out")
    expect(reach(journey)).to_contain_text("It works everywhere it can.")
    journey.at("radio")
    app.check("rolled-out")


@pytest.fixture
def bench_rigs(seeded):
    """The group lab holds sensor-1, a bench rig that declares new-ui, fast-boot and old-menu,
    which is closed as kept."""
    hold_old_menu(seeded)
    return seeded


@Task(
    "Add a standing exclusion",
    pages=3,
    through=["/flags", "/standards", "/flags/{name}"],
    free_text=["Why"],
)
@pytest.mark.changes("PUT /v1/standing-exclusions/{group}")
def test_add_a_standing_exclusion(journey, bench_rigs):
    app = journey.app
    journey.sign_in().at("Flags")
    journey.rail("Standards")
    journey.at("Standards")

    journey.press("Add exclusion", opens=True)
    journey.choose("Group", "lab")
    dialog = app.dialog()
    expect(dialog).to_contain_text("The group holds 1 device. Adding it turns 2 flags off for it at its next check-in.")
    each = dialog.get_by_role("list", name="What it does to each flag")
    expect(each).to_contain_text("new-ui: Turns it off for 1 device")
    expect(each).to_contain_text("old-menu (closed as kept): Turns it off for 1 device")
    expect(dialog).to_contain_text("old-menu is closed as kept")
    journey.type("Why", "Bench rigs run test firmware")
    app.check("add-exclusion")
    journey.confirm("Add")

    journey.at("Standards")
    exclusion = app.page.get_by_role("region", name="Standing exclusions", exact=True).locator("tbody tr").filter(
        has=app.page.get_by_text("lab", exact=True)
    )
    expect(exclusion).to_contain_text("Added by Ada Admin")
    expect(exclusion).to_contain_text("2 flags")
    app.check("exclusion-added")
    assert app.logged("add_standing_exclusion") == ("Ada Admin", {"group": "lab", "why": "Bench rigs run test firmware"})

    # A flag made before it is off for the group's device.
    journey.rail("Flags")
    journey.at("Flags")
    journey.follow("new-ui", within=main(journey))
    journey.at("new-ui")
    expect(journey.page.get_by_role("list", name="Targeting rules")).to_contain_text(
        "The project's standing exclusions keep it off for 1 device in lab"
    )
    app.check("flag-held-off")
