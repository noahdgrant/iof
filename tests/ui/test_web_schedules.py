"""The rollout schedules page of the web application (design/rollout-schedules.md)."""
import pytest
from playwright.sync_api import expect

from people import VIEWER

# What a schedule says once its wait is over and too few of the step's devices have
# confirmed the flag: sensor-1 holds it on trial, and sensor-2 has confirmed it.
WAITING = "Waiting for 90% of the step's 2 devices to confirm the flag, and 1 have"


def sign_in(app, **options):
    app.sign_in(path="schedules", heading="Rollout schedules", **options)


def fill_step(app, number, percent, wait, unit):
    row = app.dialog().get_by_role("group", name=f"Step {number}")
    row.get_by_label("Share, in percent").fill(str(percent))
    row.get_by_label("Wait").fill(str(wait))
    row.get_by_label("Unit").select_option(unit)


@pytest.fixture
def quick(page):
    """Lets the page read again at once, where a test waits for the plugin's own timer."""

    def until(app, text):
        for _ in range(50):
            app.settle()
            if text in page.get_by_role("main").inner_text():
                return
            page.reload()
        expect(page.get_by_role("main")).to_contain_text(text)

    return until


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_schedule_is_started_paused_resumed_and_stopped(app, schedules_on, quick):
    sign_in(app)
    main, dialog = app.page.get_by_role("main"), app.dialog()
    expect(main).to_contain_text("No schedules yet.")
    app.check("no-schedules")

    app.button("Start").click()
    start = dialog.get_by_role("button", name="Start")
    expect(dialog.get_by_role("group", name="Step 2")).to_be_visible()
    expect(start).to_be_disabled()
    dialog.get_by_label("Flag").fill("new-ui")
    fill_step(app, 1, 100, 2, "seconds")
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    # Lab's on decides for sensor-1, so the share picks among sensor-2 alone, which it turns on.
    expect(dialog).to_contain_text(
        "Sets 100% for all devices now. Picks 1 of the 1 remaining device IoF knows now. Every device that checks in later gets it. "
        "Turns it on for 1 device and off for none at its next check-in."
    )
    fill_step(app, 2, 100, 1, "days")
    dialog.get_by_role("button", name="Add step").click()
    expect(start).to_be_disabled()
    dialog.get_by_role("button", name="Remove step 3").click()
    # The share that must confirm has no default.
    expect(start).to_be_disabled()
    expect(dialog).to_contain_text("it never pauses itself because devices revert the flag")
    dialog.get_by_label("Must confirm").fill("90")
    expect(dialog).to_contain_text("once the wait before it is over and 90% of the devices it is on for have confirmed the flag")
    dialog.get_by_label("Pause when more devices").fill("2")
    expect(dialog).to_contain_text("It pauses itself once more than 2 devices have reverted the flag.")
    app.check("start")
    app.confirm("Start")

    expect(app.row("new-ui")).to_contain_text("All devices")
    expect(app.row("new-ui")).to_contain_text("Running")
    expect(app.row("new-ui")).to_contain_text("90% must confirm · pauses past 2 reverts")
    expect(app.row("new-ui")).to_contain_text("Step 1 of 2, which waits 2 seconds")
    target = {"plugin": "rollout-schedules", "flag": "new-ui", "group": None}
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "start"})
    held = schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/list", {})["schedules"][0]
    assert held["steps"] == [{"percent": 100, "wait_seconds": 2}, {"percent": 100, "wait_seconds": 86400}]
    assert (held["confirmed_percent"], held["revert_limit"]) == (90, 2)
    quick(app, WAITING)
    app.check("running")

    app.button("Pause").click()
    expect(dialog).to_contain_text("For all devices, at step 1 of 2 (100%)")
    expect(dialog).to_contain_text("a device that newly falls within it or joins the group still gets the flag")
    app.check("pause")
    app.confirm("Pause")
    expect(app.row("new-ui")).to_contain_text("Paused by Ada Admin")
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "pause"})

    app.button("Resume").click()
    expect(dialog).to_contain_text("It sets nothing now, and waits its step's time again: 2 seconds.")
    expect(dialog).to_contain_text("Its next step then sets 100%, once 90% of the devices it is on for have confirmed the flag.")
    app.confirm("Resume")
    expect(app.row("new-ui")).to_contain_text("Running")
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "resume"})

    app.button("Stop").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.confirm("Stop")
    expect(app.row("new-ui")).to_contain_text("Stopped by Ada Admin")
    for change in ["Pause", "Resume", "Stop"]:
        expect(app.button(change)).to_have_count(0)
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "stop"})
    app.check("stopped")

    # The log says what was done to it.
    app.settle()
    app.open("change-log?action=plugin_action")
    app.heading("Change log")
    expect(app.page.locator("tbody tr").first).to_contain_text("stopped the rollout schedule of new-ui for all devices")


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_schedule_is_started_from_a_preset(app, schedules_on):
    preset = {
        "name": "standard",
        "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}],
        "confirmed_percent": 90,
        "revert_limit": 2,
    }
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/preset-new", preset)
    sign_in(app)
    app.button("Start").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag").fill("new-ui")
    dialog.get_by_label("Preset").select_option("standard")
    # The preset gives the steps, the share and the revert limit, which are not typed.
    expect(dialog.get_by_role("group", name="Step 1")).to_have_count(0)
    expect(dialog.get_by_label("Must confirm")).to_have_count(0)
    expect(dialog).to_contain_text("Steps: 50% for 1 day, then 100%.")
    expect(dialog).to_contain_text("90% must confirm · pauses past 2 reverts. The schedule keeps these if the preset changes later.")
    expect(dialog).to_contain_text("Sets 50% for all devices now.")
    expect(dialog).to_contain_text("It pauses itself once more than 2 devices have reverted the flag.")
    app.check("preset")
    app.confirm("Start")

    expect(app.row("new-ui")).to_contain_text("90% must confirm · pauses past 2 reverts · from the preset standard")
    held = schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/list", {})["schedules"][0]
    assert (held["preset"], held["steps"]) == ("standard", preset["steps"])

    # None gives the steps back to be typed.
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/stop", {"flag": "new-ui"})
    app.page.reload()
    app.button("Start").click()
    dialog.get_by_label("Preset").select_option("")
    expect(dialog.get_by_role("group", name="Step 1")).to_be_visible()


def test_a_start_the_plugin_refuses_keeps_what_was_typed(app, schedules_on):
    step = {"percent": 50, "wait_seconds": 3600}
    start = "/v1/plugins/rollout-schedules/actions/start"
    schedules_on.api("POST", start, {"flag": "new-ui", "group": "lab", "steps": [step], "confirmed_percent": 0})
    sign_in(app)
    expect(app.row("new-ui")).to_contain_text("Group lab")
    expect(app.row("new-ui")).to_contain_text("no revert limit")

    app.button("Start").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag").fill("new-ui")
    dialog.get_by_role("combobox", name="For", exact=True).fill("lab")
    dialog.get_by_role("button", name="Remove step 2").click()
    fill_step(app, 1, 10, 1, "hours")
    dialog.get_by_label("Must confirm").fill("50")
    app.watch.expect_refusal(f"{app.server.url}/api{start}", 400)
    dialog.get_by_role("button", name="Start").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already has a schedule")
    expect(dialog.get_by_label("Flag")).to_have_value("new-ui")
    app.check("start-refused")


def test_people_are_offered_the_schedules_they_may_change(app, schedules_on):
    for group in [None, "lab"]:
        body = {"flag": "new-ui", "steps": [{"percent": 50, "wait_seconds": 3600}], "confirmed_percent": 0}
        schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/start", {**body, "group": group})
    sign_in(app, person=VIEWER)
    rows = app.page.locator("tbody tr")
    expect(rows).to_have_count(2)
    for change in ["Start", "Pause", "Stop"]:
        expect(app.button(change)).to_have_count(0)
    app.check("viewer")

    # One limited to a group sees and changes that group's alone.
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    expect(rows).to_have_count(1)
    expect(rows.get_by_role("button", name="Stop")).to_be_visible()
    app.button("Start").click()
    expect(app.dialog().get_by_role("combobox", name="For", exact=True).locator("option")).to_have_text(["Choose a group", "Group lab"])
    app.settle()
    app.dialog().get_by_role("button", name="Cancel").click()

    # One who changes only their own flags owns none of these.
    app.limit(VIEWER, {"role": "operator", "groups": None, "own_flags": True})
    expect(rows).to_have_count(2)
    app.settle()
    expect(app.button("Stop")).to_have_count(0)


def test_schedules_off(app, seeded):
    sign_in(app)
    expect(app.page.get_by_role("main")).to_contain_text("Rollout schedules are not on in this project.")
    expect(app.button("Start")).to_have_count(0)
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("Rollout schedules")).to_have_count(0)
    app.check("off")


def open_start(app, flag, percent, group=None):
    """Opens the dialog of a schedule of one step, which is complete."""
    app.button("Start").click()
    dialog = app.dialog()
    dialog.get_by_role("button", name="Remove step 2").click()
    fill_step(app, 1, percent, 1, "hours")
    dialog.get_by_label("Must confirm").fill("50")
    if group:
        dialog.get_by_role("combobox", name="For", exact=True).fill(group)
    dialog.get_by_label("Flag").fill(flag)
    return dialog, dialog.get_by_role("button", name="Start")


def test_a_start_waits_for_what_it_reaches(app, schedules_on):
    preview, held = "**/api/v1/flags/new-ui/preview", []
    sign_in(app)
    app.page.route(preview, lambda route: held.append(route))
    dialog, start = open_start(app, "new-ui", 100)
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    for _ in range(50):
        if held:
            break
        app.page.wait_for_timeout(100)
    expect(start).to_be_disabled()
    held.pop().continue_()
    expect(start).to_be_enabled()

    # One that could not be read leaves it closed too, and says why.
    app.page.unroute(preview)
    app.page.route(preview, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/preview", 500)
    fill_step(app, 1, 40, 1, "hours")
    expect(dialog.get_by_role("alert")).to_contain_text("the database is gone")
    expect(start).to_be_disabled()


def test_a_start_that_lowers_the_share_says_so(app, schedules_on):
    sign_in(app)
    lowers = "This lowers the share from 100%, so devices that have the flag on lose it."
    dialog, start = open_start(app, "new-ui", 10, "lab")
    expect(dialog).to_contain_text("It is set to on for the group lab now.")
    expect(dialog).to_contain_text("Sets 10% for the group lab now")
    expect(dialog).to_contain_text(lowers)
    expect(start).to_be_enabled()
    # Enter leads away from it.
    dialog.get_by_label("Must confirm").press("Enter")
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("lowers")
    fill_step(app, 1, 100, 1, "hours")
    expect(dialog).to_contain_text("Sets 100% for the group lab now")
    expect(dialog).not_to_contain_text(lowers)
    app.settle()
    dialog.get_by_role("button", name="Cancel").click()

    # A group with no setting of its own has had the one for all devices.
    schedules_on.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"})
    schedules_on.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "unset"})
    dialog, _ = open_start(app, "new-ui", 10, "lab")
    expect(dialog).to_contain_text("It has no setting for the group lab now, so the one for all devices, on, decides.")
    expect(dialog).to_contain_text(lowers)


def test_a_flag_is_found_by_its_name_and_must_be_active(app, schedules_on):
    # More flags hold its name than are suggested, each before it.
    for number in range(21):
        schedules_on.api("POST", "/v1/flags", {"name": f"a{number:02}-radio"})
    schedules_on.api("POST", "/v1/flags", {"name": "radio"})
    sign_in(app)
    dialog, start = open_start(app, "radio", 50)
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    expect(dialog).to_contain_text("Sets 50% for all devices now")
    expect(start).to_be_enabled()

    schedules_on.api("PUT", "/v1/flags/a00-radio/disable")
    dialog.get_by_label("Flag").fill("a00-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a00-radio is disabled, so no schedule can start. Enable it first.")
    expect(start).to_be_disabled()
    schedules_on.api("PUT", "/v1/flags/a01-radio/state", {"state": "kept"})
    dialog.get_by_label("Flag").fill("a01-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a01-radio is closed, so no schedule can start.")
    expect(start).to_be_disabled()
    schedules_on.api("PUT", "/v1/flags/a02-radio/freeze")
    dialog.get_by_label("Flag").fill("a02-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a02-radio is frozen, so no schedule can start. Unfreeze it first.")
    expect(start).to_be_disabled()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/none", 404)
    dialog.get_by_label("Flag").fill("none")
    expect(dialog.get_by_role("alert")).to_contain_text("none")
    expect(start).to_be_disabled()


def test_a_person_who_cannot_read_devices_is_told_what_a_start_sets(app, schedules_on):
    schedules_on.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.set", "flags.set-all"]})
    sign_in(app, person=VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    dialog, start = open_start(app, "new-ui", 100)
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    expect(dialog).to_contain_text("Sets 100% for all devices now.")
    expect(start).to_be_enabled()


def test_groups_are_searched_for_only_while_a_schedule_is_started(app, schedules_on):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url.split("/api", 1)[-1]) if "/v1/groups" in request.url else None)
    sign_in(app)
    app.button("Start").click()
    dialog = app.dialog()
    dialog.get_by_role("combobox", name="For", exact=True).fill("la")
    expect(dialog.get_by_role("option", name="lab", exact=True)).to_have_count(1)
    app.settle()
    assert asked and all("limit=20" in url for url in asked), asked
