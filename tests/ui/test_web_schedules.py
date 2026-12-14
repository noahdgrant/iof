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
    expect(dialog).to_contain_text("Sets 100% now: 2 of 2 devices get it at their next check-in.")
    fill_step(app, 2, 100, 1, "days")
    dialog.get_by_role("button", name="Add step").click()
    expect(start).to_be_disabled()
    dialog.get_by_role("button", name="Remove step 3").click()
    # The share that must confirm has no default.
    expect(start).to_be_disabled()
    dialog.get_by_label("Must confirm").fill("90")
    dialog.get_by_label("Pause when more devices").fill("2")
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
    expect(dialog).to_contain_text("For all devices, at 100%")
    expect(dialog).to_contain_text("a device that newly falls within it or joins the group still gets the flag")
    app.check("pause")
    app.confirm("Pause")
    expect(app.row("new-ui")).to_contain_text("Paused by Ada Admin")
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "pause"})

    app.button("Resume").click()
    expect(dialog).to_contain_text("It sets nothing, and waits its step's time again.")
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
    dialog.get_by_role("combobox", name="For", exact=True).select_option("lab")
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
