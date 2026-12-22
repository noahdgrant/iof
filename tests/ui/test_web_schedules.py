"""The rollout schedules page of the web application (design/rollout-schedules.md), and the
rollout the plugin attaches to flags and flag templates (IOF-403)."""
import re

import pytest
from playwright.sync_api import expect

from people import VIEWER

# What a schedule says once its wait is over and too few of the step's devices have
# confirmed the flag: sensor-1 holds it on trial, and sensor-2 has confirmed it.
WAITING = "Waiting for 90% of the step's 2 devices to confirm the flag, and 1 have"


def sign_in(app, **options):
    app.sign_in(path="schedules", heading="Rollout schedules", **options)


def starts_from(dialog, schedule_template):
    """The card in the create form for `schedule_template`, or for Custom when it is ""."""
    return dialog.get_by_role("radio", name=schedule_template or "Custom", exact=True)


def choose_schedule_template(dialog, schedule_template):
    """Starts the schedule in the create form from `schedule_template`, or from its own steps when it is ""."""
    if schedule_template:
        dialog.get_by_role("radio", name="From a schedule template").check()
    starts_from(dialog, schedule_template).check()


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
def test_a_schedule_is_created_paused_resumed_and_stopped(app, schedules_on, quick):
    sign_in(app)
    main, dialog = app.page.get_by_role("main"), app.dialog()
    expect(main).to_contain_text("No schedules yet.")
    app.check("no-schedules")

    app.button("Create").click()
    create = dialog.get_by_role("button", name="Create")
    expect(dialog.get_by_role("group", name="Step 2")).to_be_visible()
    expect(create).to_be_disabled()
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
    expect(create).to_be_disabled()
    dialog.get_by_role("button", name="Remove step 3").click()
    # The share that must confirm has no default.
    expect(create).to_be_disabled()
    expect(dialog).to_contain_text("it never pauses itself because devices revert the flag")
    dialog.get_by_label("Must confirm").fill("90")
    expect(dialog).to_contain_text("once the wait before it is over and 90% of the devices it is on for have confirmed the flag")
    dialog.get_by_label("Pause when more devices").fill("2")
    expect(dialog).to_contain_text("It pauses itself once more than 2 devices have reverted the flag.")
    app.check("create")
    app.confirm("Create")

    expect(app.row("new-ui")).to_contain_text("All devices")
    expect(app.row("new-ui")).to_contain_text("Running")
    expect(app.row("new-ui")).to_contain_text("90% must confirm · pauses past 2 reverts")
    expect(app.row("new-ui")).to_contain_text("Step 1 of 2, which waits 2 seconds")
    target = {"plugin": "rollout-schedules", "flag": "new-ui", "group": None}
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "create"})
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

    # Stop is in the row's menu, after Edit, and marked as a change that ends something.
    app.button("Actions for new-ui").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Edit schedule", "Stop schedule"])
    expect(app.page.get_by_role("menuitem", name="Stop schedule")).to_have_class(re.compile(r"\btext-crit\b"))
    app.page.get_by_role("menuitem", name="Stop schedule").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.confirm("Stop")
    expect(app.row("new-ui")).to_contain_text("Stopped by Ada Admin")
    for change in ["Pause", "Resume", "Actions for new-ui"]:
        expect(app.button(change)).to_have_count(0)
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "stop"})
    app.check("stopped")

    # The log says what was done to it.
    app.settle()
    app.open("history?action=plugin_action")
    app.heading("History")
    expect(app.page.locator("tbody tr").first).to_contain_text("stopped the rollout schedule of new-ui for all devices")
    expect(app.page.locator("tbody")).to_contain_text("created the rollout schedule of new-ui for all devices")
    app.check("history")


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_schedule_is_created_from_a_schedule_template(app, schedules_on):
    schedule_template = {
        "name": "standard",
        "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}],
        "confirmed_percent": 90,
        "revert_limit": 2,
    }
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/schedule-template-create", schedule_template)
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag").fill("new-ui")
    choose_schedule_template(dialog, "standard")
    # The schedule template gives the steps, the share and the revert limit, which are not typed.
    expect(dialog.get_by_role("group", name="Step 1")).to_have_count(0)
    expect(dialog.get_by_label("Must confirm")).to_have_count(0)
    expect(starts_from(dialog, "standard")).to_be_checked()
    expect(dialog.get_by_role("radiogroup", name="Schedule template")).to_contain_text("50% for 1 day, then 100% · 90% must confirm · pauses past 2 reverts")
    expect(dialog).to_contain_text("The schedule keeps these if the schedule template is edited later.")
    expect(dialog).to_contain_text("Sets 50% for all devices now.")
    expect(dialog).to_contain_text("It pauses itself once more than 2 devices have reverted the flag.")
    app.check("schedule-template")
    app.confirm("Create")

    expect(app.row("new-ui")).to_contain_text("90% must confirm · pauses past 2 reverts · from the schedule template standard")
    held = schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/list", {})["schedules"][0]
    assert (held["schedule_template"], held["steps"]) == ("standard", schedule_template["steps"])

    # None gives the steps back to be typed.
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/stop", {"flag": "new-ui"})
    app.page.reload()
    app.button("Create").click()
    choose_schedule_template(dialog, "")
    expect(dialog.get_by_role("group", name="Step 1")).to_be_visible()


ACTIONS = "/v1/plugins/rollout-schedules/actions"

STANDARD = {
    "name": "standard",
    "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}],
    "confirmed_percent": 90,
    "revert_limit": 2,
}


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_schedule_is_edited_from_its_current_step(app, schedules_on, quick):
    """IOF-410: the steps taken and the current step's percent are shown and kept, and the rest
    can change."""
    steps = [{"percent": 10, "wait_seconds": 1}, {"percent": 50, "wait_seconds": 3600}, {"percent": 100, "wait_seconds": 0}]
    schedules_on.api("POST", f"{ACTIONS}/create", {"flag": "new-ui", "steps": steps, "confirmed_percent": 0, "revert_limit": 2})
    sign_in(app)
    quick(app, "Step 2 of 3")

    app.change("new-ui", "Edit schedule")
    dialog = app.dialog()
    expect(dialog).to_contain_text("For all devices, at step 2 of 3 (50%)")
    expect(dialog).to_contain_text("It sets nothing now, and goes on running.")
    expect(dialog).to_contain_text("Step 1: 10%, then waited 1 second. Taken.")
    current = dialog.get_by_role("group", name="Step 2, the current one")
    expect(current).to_contain_text("50%")
    expect(current.get_by_label("Share, in percent")).to_have_count(0)
    expect(current.get_by_label("Wait")).to_have_value("1")
    expect(current.get_by_label("Unit")).to_have_value("hours")
    expect(dialog.get_by_role("group", name="Step 3")).to_be_visible()
    expect(dialog.get_by_label("Must confirm")).to_have_value("0")
    expect(dialog.get_by_label("Pause when more devices")).to_have_value("2")

    current.get_by_label("Wait").fill("30")
    current.get_by_label("Unit").select_option("minutes")
    fill_step(app, 3, 20, 1, "hours")
    # A later step may lower the share, as at create, and the dialog says so.
    expect(dialog).to_contain_text("Step 3 sets 20%, below the 50% of the current step, so devices that have the flag on lose it when it is taken.")
    dialog.get_by_role("button", name="Add step").click()
    fill_step(app, 4, 100, 0, "seconds")
    dialog.get_by_label("Pause when more devices").fill("")
    expect(dialog).to_contain_text("it never pauses itself because devices revert the flag")
    app.check("edit")
    app.confirm("Save")

    expect(app.row("new-ui")).to_contain_text("Running")
    expect(app.row("new-ui")).to_contain_text("Step 2 of 4, which waits 30 minutes")
    expect(app.row("new-ui")).to_contain_text("0% must confirm · no revert limit")
    held = schedules_on.api("POST", f"{ACTIONS}/list", {})["schedules"][0]
    assert held["steps"] == [steps[0], {"percent": 50, "wait_seconds": 1800}, {"percent": 20, "wait_seconds": 3600}, {"percent": 100, "wait_seconds": 0}]
    assert held["revert_limit"] is None
    target = {"plugin": "rollout-schedules", "flag": "new-ui", "group": None}
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "edit"})


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_an_edit_copies_a_schedule_templates_later_steps_and_a_paused_schedule_stays_paused(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "low", "steps": [{"percent": 25, "wait_seconds": 0}]})
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    schedules_on.api("POST", f"{ACTIONS}/create", {"flag": "new-ui", "steps": [{"percent": 25, "wait_seconds": 3600}], "confirmed_percent": 0})
    schedules_on.api("POST", f"{ACTIONS}/pause", {"flag": "new-ui"})
    sign_in(app)
    expect(app.row("new-ui")).to_contain_text("Paused")

    app.change("new-ui", "Edit schedule")
    dialog = app.dialog()
    expect(dialog).to_contain_text("It sets nothing now, and stays paused.")
    # It starts from the schedule's own plan, and a schedule template is picked from cards that
    # say what each would give from the current step on.
    expect(starts_from(dialog, "")).to_be_checked()
    dialog.get_by_role("radio", name="From a schedule template").check()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    templates = dialog.get_by_role("radiogroup", name="Schedule template")
    expect(templates).to_contain_text("No step above 25% · 90% must confirm · pauses past 2 reverts")
    expect(templates).to_contain_text("Later steps: 50% for 1 day, then 100% · 90% must confirm · pauses past 2 reverts")
    # A schedule template with no step above the current one gives no later step.
    starts_from(dialog, "low").check()
    expect(dialog.get_by_role("alert")).to_contain_text("The schedule template low has no step above the current step's 25%")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    starts_from(dialog, "standard").check()
    expect(dialog).to_contain_text("Its steps at or below 25% are left out, and the current step keeps its wait.")
    expect(dialog.get_by_role("group", name="Step 1, the current one")).to_contain_text("then waits 1 hour, as it does now")
    app.check("edit-schedule-template")
    app.confirm("Save")

    expect(app.row("new-ui")).to_contain_text("Paused")
    expect(app.row("new-ui")).to_contain_text("90% must confirm · pauses past 2 reverts · from the schedule template standard")
    held = schedules_on.api("POST", f"{ACTIONS}/list", {})["schedules"][0]
    assert held["steps"] == [{"percent": 25, "wait_seconds": 3600}, *STANDARD["steps"]]


def test_an_edit_dialog_says_when_the_schedule_changed_under_it(app, schedules_on):
    steps = [{"percent": 10, "wait_seconds": 3600}, {"percent": 50, "wait_seconds": 0}]
    schedules_on.api("POST", f"{ACTIONS}/create", {"flag": "new-ui", "steps": steps, "confirmed_percent": 0})
    sign_in(app)
    app.change("new-ui", "Edit schedule")
    dialog = app.dialog()
    expect(dialog.get_by_role("group", name="Step 2")).to_be_visible()

    # Someone else gives it another later step while the dialog is open.
    edited = [steps[0], {"percent": 75, "wait_seconds": 0}]
    schedules_on.api("POST", f"{ACTIONS}/edit", {"flag": "new-ui", "step": 1, "steps": edited, "confirmed_percent": 0})
    # The page reads the schedules again, as it does when its tab is shown.
    with app.page.expect_response(lambda answer: answer.url.endswith("/actions/list")):
        app.page.evaluate("document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))")
    expect(dialog.get_by_role("status")).to_contain_text("This has changed since you opened it.")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    dialog.get_by_role("button", name="Reload").click()
    expect(dialog.get_by_role("group", name="Step 2").get_by_label("Share, in percent")).to_have_value("75")
    expect(dialog.get_by_role("button", name="Save")).to_be_enabled()


def rollout_names_schedule_template(server, flag, schedule_template):
    """Sets `flag`'s rollout, the plugin's attachment, to name `schedule_template`, which the
    plugin holds to one there is."""
    server.api("PUT", f"/v1/flags/{flag}/attachments/rollout-schedules/rollout", {"schedule_template": schedule_template})


def test_the_create_form_picks_the_schedule_template_the_flags_rollout_names(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "slow", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "slow")
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    expect(starts_from(dialog, "")).to_be_checked()
    dialog.get_by_label("Flag").fill("new-ui")
    expect(starts_from(dialog, "slow")).to_be_checked()
    expect(dialog).to_contain_text("The flag's rollout picks this schedule template.")
    # The flag's own comes first, marked as its own.
    templates = dialog.get_by_role("radiogroup", name="Schedule template").locator("label")
    expect(templates.first.get_by_role("radio")).to_have_accessible_name("slow")
    expect(templates.first).to_contain_text("this flag's")
    expect(templates.first).to_contain_text("5% for 1 hour")
    expect(templates.nth(1)).not_to_contain_text("this flag's")
    app.check("picked")

    # The operator chooses another, or none.
    choose_schedule_template(dialog, "")
    expect(dialog.get_by_role("group", name="Step 1")).to_be_visible()
    expect(dialog).to_contain_text("The flag's rollout picks the schedule template slow.")
    choose_schedule_template(dialog, "standard")
    expect(starts_from(dialog, "standard")).to_be_checked()
    expect(dialog).to_contain_text("The flag's rollout picks the schedule template slow.")
    app.confirm("Create")
    expect(app.row("new-ui")).to_contain_text("from the schedule template standard")

    # A flag whose rollout names no schedule template says so.
    schedules_on.api("POST", "/v1/flags", {"name": "radio"})
    app.button("Create").click()
    dialog.get_by_label("Flag").fill("radio")
    expect(dialog).to_contain_text("The flag's rollout names no schedule template.")
    expect(starts_from(dialog, "")).to_be_checked()


def test_another_flag_in_the_create_form_drops_the_schedule_template_the_first_picked(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "slow", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "slow")
    schedules_on.api("POST", "/v1/flags", {"name": "radio"})
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    expect(starts_from(dialog, "slow")).to_be_checked()

    # Until the plugin answers for the other flag, the form holds neither schedule template nor Create.
    held = []
    app.page.route(f"**/api{ACTIONS}/schedule-template-for", lambda route: held.append(route), times=1)
    dialog.get_by_label("Flag", exact=True).fill("radio")
    expect(dialog.get_by_role("group", name="Step 1")).to_be_visible()
    expect(starts_from(dialog, "")).to_be_checked()
    expect(dialog).not_to_contain_text("picks this schedule template")
    fill_step(app, 1, 50, 0, "seconds")
    fill_step(app, 2, 100, 0, "seconds")
    dialog.get_by_label("Must confirm").fill("90")
    expect(dialog).to_contain_text("Sets 50% for all devices now.")
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    for _ in range(100):
        if held:
            break
        app.page.wait_for_timeout(50)
    assert len(held) == 1
    held[0].continue_()
    expect(dialog).to_contain_text("The flag's rollout names no schedule template.")
    expect(starts_from(dialog, "")).to_be_checked()
    expect(dialog.get_by_role("button", name="Create")).to_be_enabled()
    app.confirm("Create")
    expect(app.row("radio")).not_to_contain_text("from the schedule template")


def test_a_schedule_template_for_that_fails_is_shown(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    sign_in(app)
    url = f"{app.server.url}/api{ACTIONS}/schedule-template-for"
    app.watch.expect_refusal(url, 500)
    app.page.route(url, lambda route: route.fulfill(status=500, json={"error": "the plugin is gone"}))
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    expect(dialog).to_contain_text("the plugin is gone")
    # The form sends what it shows, so the operator may still create it on steps of their own.
    expect(starts_from(dialog, "")).to_be_enabled()
    fill_step(app, 1, 50, 0, "seconds")
    fill_step(app, 2, 100, 0, "seconds")
    dialog.get_by_label("Must confirm").fill("90")
    expect(dialog).to_contain_text("Sets 50% for all devices now.")
    expect(dialog.get_by_role("button", name="Create")).to_be_enabled()


def held_route(app, url):
    """Holds the next request to `url` until the test continues it, and returns the held list."""
    held = []
    app.page.route(url, lambda route: held.append(route), times=1)
    return held


def wait_held(app, held):
    for _ in range(100):
        if held:
            return held[0]
        app.page.wait_for_timeout(50)
    raise AssertionError("the request was never made")


def test_the_schedule_template_is_chosen_only_once_the_rollout_has_picked(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "slow", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "slow")
    sign_in(app)
    held = held_route(app, f"**/api{ACTIONS}/schedule-template-for")
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    # A late answer would overwrite a choice made meanwhile, so there is none to make.
    route = wait_held(app, held)
    expect(starts_from(dialog, "")).to_be_disabled()
    expect(dialog.get_by_role("radio", name="From a schedule template")).to_be_disabled()
    expect(dialog).to_contain_text("Reading the flag's schedule template")
    route.continue_()
    expect(starts_from(dialog, "slow")).to_be_checked()
    expect(starts_from(dialog, "standard")).to_be_enabled()
    expect(dialog).not_to_contain_text("Reading the flag's schedule template")
    choose_schedule_template(dialog, "standard")
    app.page.wait_for_timeout(300)
    expect(starts_from(dialog, "standard")).to_be_checked()
    app.confirm("Create")
    expect(app.row("new-ui")).to_contain_text("from the schedule template standard")


def test_create_waits_for_the_schedule_templates_to_be_read(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "slow", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "slow")
    sign_in(app)
    held = held_route(app, f"**/api{ACTIONS}/schedule-template-list")
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    fill_step(app, 1, 50, 0, "seconds")
    fill_step(app, 2, 100, 0, "seconds")
    dialog.get_by_label("Must confirm").fill("90")
    expect(dialog).to_contain_text("Sets 50% for all devices now.")
    route = wait_held(app, held)
    expect(dialog.get_by_role("button", name="Create")).to_be_disabled()
    route.continue_()
    expect(starts_from(dialog, "slow")).to_be_checked()
    expect(dialog.get_by_role("button", name="Create")).to_be_enabled()


def test_a_schedule_template_created_after_the_create_form_opened_is_picked(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    rollout_names_schedule_template(schedules_on, "new-ui", "standard")
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    expect(starts_from(dialog, "")).to_be_checked()
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "late", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "late")
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    expect(starts_from(dialog, "late")).to_be_checked()
    expect(dialog).to_contain_text("The flag's rollout picks this schedule template.")


def test_a_schedule_template_created_after_a_create_form_with_none_opened_is_picked(app, schedules_on):
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    expect(dialog.get_by_role("group", name="Step 1")).to_be_visible()
    expect(dialog.get_by_role("radiogroup", name="Starts from")).to_have_count(0)
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": "late", "steps": [{"percent": 5, "wait_seconds": 3600}]})
    rollout_names_schedule_template(schedules_on, "new-ui", "late")
    dialog.get_by_label("Flag", exact=True).fill("new-ui")
    expect(starts_from(dialog, "late")).to_be_checked()
    expect(dialog).to_contain_text("The flag's rollout picks this schedule template.")


@pytest.mark.changes(
    "POST /v1/flag-templates",
    "PUT /v1/flags/{name}/attachments/{plugin}/{attachment}",
    "DELETE /v1/flags/{name}/attachments/{plugin}/{attachment}",
)
def test_a_template_gives_its_flags_a_rollout_which_is_edited_and_detached(app, schedules_on):
    for name, percent in [("standard", 50), ("slow", 5), ("quick", 75)]:
        steps = [{"percent": percent, "wait_seconds": 3600}]
        schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", {**STANDARD, "name": name, "steps": steps})
    app.sign_in(path="flag-templates", heading="Flag templates")
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Name").fill("radio-change")
    rollout = dialog.get_by_role("group", name="Rollout")
    # The schedule template is a list once the plugin has listed them, and typed until then.
    rollout.get_by_role("combobox", name="Schedule template").select_option("slow")
    app.check("template-rollout")

    # The plugin checks what is saved: a schedule template removed meanwhile is refused.
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-delete", {"name": "slow"})
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flag-templates", 400)
    dialog.get_by_role("button", name="Create", exact=True).click()
    expect(dialog.get_by_role("alert")).to_contain_text('the plugin "rollout-schedules" refuses the attachment "rollout"')
    app.check("template-rollout-refused")
    rollout.get_by_role("combobox", name="Schedule template").select_option("standard")
    app.confirm("Create")
    expect(app.page.locator("tbody tr").filter(has_text="radio-change")).to_contain_text("Attachments: Rollout")

    # A flag made from it has the rollout, which Create picks, and no section of the plugin's
    # attachment while the flag is active.
    schedules_on.api("POST", "/v1/flags", {"name": "radio", "template": "radio-change"})
    app.open("flags/radio")
    app.heading("radio")
    schedules = app.page.get_by_role("region", name="Schedules")
    expect(schedules).to_contain_text("No schedule is running for this flag.")
    expect(app.page.get_by_role("region", name="Rollout")).to_have_count(0)
    schedules.get_by_role("button", name="Create").click()
    dialog = app.dialog()
    expect(starts_from(dialog, "standard")).to_be_checked()
    expect(dialog).to_contain_text("The flag's rollout picks this schedule template.")
    app.check("flag-rollout")
    dialog.get_by_role("button", name="Cancel").click()

    # A closed flag takes no schedule, and its rollout is a section of its own, edited and
    # detached there.
    schedules_on.api("PUT", "/v1/flags/radio/state", {"state": "kept"})
    app.page.reload()
    app.heading("radio")
    section = app.page.get_by_role("region", name="Rollout")
    expect(section).to_contain_text("standard")
    expect(schedules).to_have_count(0)
    app.button("Edit Rollout").click()
    dialog.get_by_role("combobox", name="Schedule template").select_option("quick")
    app.confirm("Save")
    expect(section).to_contain_text("quick")
    assert app.logged("set_flag_attachment")[1] == {
        "flag": "radio",
        "plugin": "rollout-schedules",
        "attachment": "rollout",
        "value": {"schedule_template": "quick"},
    }
    app.button("Detach Rollout").click()
    app.confirm("Detach")
    expect(section).to_contain_text("Not attached.")
    assert app.logged("remove_flag_attachment")[1]["flag"] == "radio"

    # A plugin that is off keeps its attachments, marked so, on the flag and in the template.
    rollout_names_schedule_template(schedules_on, "radio", "quick")
    schedules_on.api("PUT", "/v1/plugins/rollout-schedules/enabled", {"enabled": False})
    app.open("flags/radio")
    app.heading("radio")
    section = app.page.get_by_role("region", name="Rollout")
    expect(section).to_contain_text("Plugin off")
    expect(section).to_contain_text("quick")
    expect(app.button("Edit Rollout")).to_have_count(0)
    app.check("flag-rollout-plugin-off")
    app.open("flag-templates")
    app.heading("Flag templates")
    app.button("radio-change").click()
    kept = dialog.get_by_role("group", name="Rollout")
    expect(kept).to_contain_text("Plugin off")
    expect(kept).to_contain_text("kept as it is")
    app.check("template-rollout-plugin-off")


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_schedule_templates_are_created_edited_and_removed(app, schedules_on):
    sign_in(app)
    app.page.get_by_role("link", name="Schedule templates").click()
    app.heading("Schedule templates")
    main, dialog = app.page.get_by_role("main"), app.dialog()
    expect(main).to_contain_text("No schedule templates yet.")
    app.check("no-schedule-templates")

    app.button("Create").click()
    create = dialog.get_by_role("button", name="Create")
    expect(create).to_be_disabled()
    dialog.get_by_label("Name").fill("a b")
    expect(dialog).to_contain_text("A name is ASCII letters, digits, - and _")
    dialog.get_by_label("Name").fill("standard")
    fill_step(app, 1, 10, 1, "days")
    fill_step(app, 2, 100, 0, "seconds")
    dialog.get_by_label("Must confirm").fill("90")
    dialog.get_by_label("Pause when more devices").fill("2")
    expect(dialog).to_contain_text("It pauses itself once more than 2 devices have reverted the flag.")
    app.check("create-schedule-template")
    app.confirm("Create")
    expect(app.row("standard")).to_contain_text("10% for 1 day, then 100%")
    expect(app.row("standard")).to_contain_text("90% must confirm · pauses past 2 reverts")
    schedule_template = {**STANDARD, "steps": [{"percent": 10, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}]}
    assert schedules_on.api("POST", f"{ACTIONS}/schedule-template-list", {})["schedule_templates"] == [{**schedule_template, "chosen_in": []}]
    detail = {"plugin": "rollout-schedules", "flag": None, "group": None}
    assert app.logged("plugin_action") == ("Ada Admin", {**detail, "action": "schedule-template-create"})
    app.check("listed")

    # Editing it starts from what it holds.
    app.button("Edit standard").click()
    expect(dialog.get_by_role("group", name="Step 1").get_by_label("Wait")).to_have_value("1")
    expect(dialog.get_by_role("group", name="Step 1").get_by_label("Unit")).to_have_value("days")
    expect(dialog.get_by_label("Must confirm")).to_have_value("90")
    fill_step(app, 1, 25, 2, "hours")
    dialog.get_by_label("Pause when more devices").fill("")
    expect(dialog).to_contain_text("never pauses itself")
    app.check("edit-schedule-template")
    app.confirm("Save")
    expect(app.row("standard")).to_contain_text("25% for 2 hours, then 100%")
    expect(app.row("standard")).to_contain_text("no revert limit")
    assert app.logged("plugin_action") == ("Ada Admin", {**detail, "action": "schedule-template-edit"})

    app.button("Delete standard").click()
    expect(dialog).to_contain_text("A schedule created from it goes on")
    app.check("remove-schedule-template")
    app.confirm("Delete")
    expect(main).to_contain_text("No schedule templates yet.")
    assert schedules_on.api("POST", f"{ACTIONS}/schedule-template-list", {})["schedule_templates"] == []
    assert app.logged("plugin_action") == ("Ada Admin", {**detail, "action": "schedule-template-delete"})

    # The way back.
    app.page.get_by_role("navigation", name="Breadcrumb").get_by_role("link", name="Rollout schedules").click()
    app.heading("Rollout schedules")


def test_a_reader_sees_the_schedule_templates_and_no_control(app, schedules_on):
    schedules_on.api("POST", f"{ACTIONS}/schedule-template-create", STANDARD)
    app.sign_in(path="schedules/templates", heading="Schedule templates", person=VIEWER)
    expect(app.row("standard")).to_contain_text("50% for 1 day, then 100%")
    for change in ["Create", "Edit standard", "Delete standard"]:
        expect(app.button(change)).to_have_count(0)
    app.check("reader")

    # An editor sets the flags they own, but a schedule template reaches every flag.
    app.give(VIEWER, "editor")
    expect(app.row("standard")).to_be_visible()
    expect(app.button("Create")).to_have_count(0)


def test_a_create_the_plugin_refuses_keeps_what_was_typed(app, schedules_on):
    step = {"percent": 50, "wait_seconds": 3600}
    create = "/v1/plugins/rollout-schedules/actions/create"
    schedules_on.api("POST", create, {"flag": "new-ui", "group": "lab", "steps": [step], "confirmed_percent": 0})
    sign_in(app)
    expect(app.row("new-ui")).to_contain_text("Group lab")
    expect(app.row("new-ui")).to_contain_text("no revert limit")

    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_label("Flag").fill("new-ui")
    dialog.get_by_role("combobox", name="For", exact=True).fill("lab")
    dialog.get_by_role("button", name="Remove step 2").click()
    fill_step(app, 1, 10, 1, "hours")
    dialog.get_by_label("Must confirm").fill("50")
    app.watch.expect_refusal(f"{app.server.url}/api{create}", 400)
    dialog.get_by_role("button", name="Create").click()
    expect(dialog.get_by_role("alert")).to_contain_text("already has a schedule")
    expect(dialog.get_by_label("Flag")).to_have_value("new-ui")
    app.check("create-refused")


def test_people_are_offered_the_schedules_they_may_change(app, schedules_on):
    for group in [None, "lab"]:
        body = {"flag": "new-ui", "steps": [{"percent": 50, "wait_seconds": 3600}], "confirmed_percent": 0}
        schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/create", {**body, "group": group})
    sign_in(app, person=VIEWER)
    rows = app.page.locator("tbody tr")
    expect(rows).to_have_count(2)
    expect(app.button("Create")).to_have_count(0)
    expect(rows.get_by_role("button")).to_have_count(0)
    app.check("viewer")

    # An editor owns none of these, so changes none.
    app.give(VIEWER, "editor")
    expect(rows).to_have_count(2)
    app.settle()
    expect(rows.get_by_role("button")).to_have_count(0)

    # Once they own the flag, they change both of its schedules, and edit them.
    schedules_on.api("PUT", f"/v1/flags/new-ui/owners/person/{app.id_of(VIEWER)}")
    app.settle()
    app.page.reload()
    for of in ["new-ui", "new-ui for group lab"]:
        expect(app.button(f"Actions for {of}")).to_be_visible()
    app.button("Actions for new-ui for group lab").click()
    expect(app.page.get_by_role("menuitem")).to_have_text(["Edit schedule", "Stop schedule"])


def test_schedules_off(app, seeded):
    sign_in(app)
    expect(app.page.get_by_role("main")).to_contain_text("Rollout schedules are not on in this project.")
    expect(app.button("Create")).to_have_count(0)
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("Rollout schedules")).to_have_count(0)
    app.check("off")


def open_create(app, flag, percent, group=None):
    """Opens the dialog of a schedule of one step, which is complete."""
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_role("button", name="Remove step 2").click()
    fill_step(app, 1, percent, 1, "hours")
    dialog.get_by_label("Must confirm").fill("50")
    if group:
        dialog.get_by_role("combobox", name="For", exact=True).fill(group)
    dialog.get_by_label("Flag").fill(flag)
    return dialog, dialog.get_by_role("button", name="Create")


def test_a_create_waits_for_what_it_reaches(app, schedules_on):
    preview, held = "**/api/v1/flags/new-ui/preview", []
    sign_in(app)
    app.page.route(preview, lambda route: held.append(route))
    dialog, create = open_create(app, "new-ui", 100)
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    for _ in range(50):
        if held:
            break
        app.page.wait_for_timeout(100)
    expect(create).to_be_disabled()
    held.pop().continue_()
    expect(create).to_be_enabled()

    # One that could not be read leaves it closed too, and says why.
    app.page.unroute(preview)
    app.page.route(preview, lambda route: route.fulfill(status=500, json={"error": "the database is gone"}))
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/new-ui/preview", 500)
    fill_step(app, 1, 40, 1, "hours")
    expect(dialog.get_by_role("alert")).to_contain_text("the database is gone")
    expect(create).to_be_disabled()


def test_a_create_that_lowers_the_share_says_so(app, schedules_on):
    sign_in(app)
    lowers = "This lowers the share from 100%, so devices that have the flag on lose it."
    dialog, create = open_create(app, "new-ui", 10, "lab")
    expect(dialog).to_contain_text("It is set to on for the group lab now.")
    expect(dialog).to_contain_text("Sets 10% for the group lab now")
    expect(dialog).to_contain_text(lowers)
    expect(create).to_be_enabled()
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
    dialog, _ = open_create(app, "new-ui", 10, "lab")
    expect(dialog).to_contain_text("It has no setting for the group lab now, so the one for all devices, on, decides.")
    expect(dialog).to_contain_text(lowers)


def test_a_flag_is_found_by_its_name_and_must_be_active(app, schedules_on):
    # More flags hold its name than are suggested, each before it.
    for number in range(21):
        schedules_on.api("POST", "/v1/flags", {"name": f"a{number:02}-radio"})
    schedules_on.api("POST", "/v1/flags", {"name": "radio"})
    sign_in(app)
    dialog, create = open_create(app, "radio", 50)
    expect(dialog).to_contain_text("It has no setting for all devices now.")
    expect(dialog).to_contain_text("Sets 50% for all devices now")
    expect(create).to_be_enabled()

    schedules_on.api("PUT", "/v1/flags/a00-radio/disable")
    dialog.get_by_label("Flag").fill("a00-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a00-radio is disabled, so no schedule can be created. Enable it first.")
    expect(create).to_be_disabled()
    schedules_on.api("PUT", "/v1/flags/a01-radio/state", {"state": "kept"})
    dialog.get_by_label("Flag").fill("a01-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a01-radio is closed, so no schedule can be created.")
    expect(create).to_be_disabled()
    schedules_on.api("PUT", "/v1/flags/a02-radio/freeze")
    dialog.get_by_label("Flag").fill("a02-radio")
    expect(dialog.get_by_role("alert")).to_have_text("a02-radio is frozen, so no schedule can be created. Unfreeze it first.")
    expect(create).to_be_disabled()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/none", 404)
    dialog.get_by_label("Flag").fill("none")
    expect(dialog.get_by_role("alert")).to_contain_text("none")
    expect(create).to_be_disabled()


def test_groups_are_searched_for_only_while_a_schedule_is_created(app, schedules_on):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url.split("/api", 1)[-1]) if "/v1/groups" in request.url else None)
    sign_in(app)
    app.button("Create").click()
    dialog = app.dialog()
    dialog.get_by_role("combobox", name="For", exact=True).fill("la")
    expect(dialog.get_by_role("option", name="lab", exact=True)).to_have_count(1)
    app.settle()
    assert asked and all("limit=20" in url for url in asked), asked


def reach(app):
    """The bar on a flag's page that says how far it reaches and offers the next step."""
    return app.page.get_by_role("region", name="Reach", exact=True)


def test_the_reach_bar_creates_a_schedule_for_its_flag(app, schedules_on):
    app.sign_in(path="flags/new-ui", heading="new-ui")
    bar = reach(app)
    # Lab has it, so widening it in steps comes next.
    expect(bar.get_by_role("button")).to_have_text(["Create a schedule", "Turn on for a group", "Turn on for a percentage"])
    bar.get_by_role("button", name="Create a schedule").click()
    expect(app.page.get_by_role("dialog", name="Create a schedule")).to_be_visible()
    expect(app.dialog().get_by_label("Flag")).to_have_value("new-ui")
    app.check("reach-create-schedule")
    app.dialog().get_by_role("button", name="Cancel").click()


def test_the_reach_bar_offers_no_schedule_where_the_plugin_is_off(app, seeded):
    app.sign_in(path="flags/new-ui", heading="new-ui")
    expect(reach(app).get_by_role("button")).to_have_text(["Turn on for a group", "Turn on for a percentage"])


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_the_reach_bar_says_where_a_running_schedule_is_and_pauses_it(app, schedules_on):
    steps = [{"percent": 25, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}]
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/create", {"flag": "new-ui", "steps": steps, "confirmed_percent": 90})
    app.sign_in(path="flags/new-ui", heading="new-ui")
    bar = reach(app)
    expect(bar.get_by_role("heading", level=2)).to_have_text("On for 25% of devices, and 1 group")
    expect(bar).to_contain_text(
        "The schedule is at step 1 of 2 (25%). It goes to 100% once 90% of the devices it is on for have confirmed the flag."
    )
    expect(bar).to_contain_text("The schedule raises it. A change by hand pauses the schedule.")
    expect(bar.get_by_role("button", name="Create a schedule")).to_have_count(0)
    app.check("reach-schedule")

    bar.get_by_role("button", name="Pause the schedule").click()
    expect(app.page.get_by_role("dialog", name="Pause the schedule of new-ui")).to_be_visible()
    app.confirm("Pause")
    target = {"plugin": "rollout-schedules", "flag": "new-ui", "group": None}
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "pause"})
    expect(bar).to_contain_text("The schedule is paused at step 1 of 2 (25%)")
    expect(bar.get_by_role("button", name="Resume the schedule")).to_be_visible()
    expect(bar.get_by_role("button", name="Pause the schedule")).to_have_count(0)
    app.check("reach-schedule-paused")


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_flags_page_lists_each_of_its_schedules_and_stops_one(app, schedules_on):
    body = {"flag": "new-ui", "steps": [{"percent": 25, "wait_seconds": 86400}], "confirmed_percent": 90}
    for group in [None, "lab"]:
        schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/create", {**body, "group": group})
    app.sign_in(path="flags/new-ui", heading="new-ui")
    section = app.page.get_by_role("region", name="Schedules")
    everyone, lab = section.get_by_role("listitem", name="All devices"), section.get_by_role("listitem", name="Group lab")
    expect(everyone).to_contain_text("Running")
    expect(lab).to_contain_text("Running")
    # Pause is the common move; Stop is in the row's menu.
    for each, of in [(everyone, "new-ui"), (lab, "new-ui for group lab")]:
        expect(each.get_by_role("button")).to_have_count(2)
        expect(each.get_by_role("button", name="Pause", exact=True)).to_be_visible()
        expect(each.get_by_role("button", name=f"Actions for {of}")).to_be_visible()
    # The one for all devices comes first.
    assert section.locator("li[aria-label]").evaluate_all("rows => rows.map((row) => row.ariaLabel)") == ["All devices", "Group lab"]
    expect(section.get_by_role("button", name="Create")).to_be_visible()
    # The plugin's actions have no generic forms beside them.
    expect(app.page.get_by_role("region", name="Plugin actions")).to_have_count(0)
    app.check("flag-schedules")

    app.change("new-ui for group lab", "Stop schedule")
    dialog = app.page.get_by_role("dialog", name="Stop the schedule of new-ui")
    expect(dialog).to_contain_text("For the group lab")
    app.confirm("Stop")
    target = {"plugin": "rollout-schedules", "flag": "new-ui", "group": "lab"}
    assert app.logged("plugin_action") == ("Ada Admin", {**target, "action": "stop"})
    expect(lab).to_have_count(0)
    expect(everyone).to_contain_text("Running")


def test_a_flags_page_has_its_schedules_section_before_any_runs(app, schedules_on):
    app.sign_in(path="flags/new-ui", heading="new-ui")
    expect(reach(app).get_by_role("button", name="Create a schedule")).to_be_visible()
    section = app.page.get_by_role("region", name="Schedules")
    expect(section).to_contain_text("No schedule is running for this flag.")
    expect(section.get_by_role("listitem")).to_have_count(0)
    expect(section.get_by_role("button", name="Create")).to_be_visible()
    expect(app.page.get_by_role("region", name="Rollout")).to_have_count(0)
    expect(app.page.get_by_role("region", name="Plugin actions")).to_have_count(0)


def test_a_frozen_flags_page_offers_no_resume(app, schedules_on):
    actions = "/v1/plugins/rollout-schedules/actions"
    body = {"flag": "new-ui", "steps": [{"percent": 25, "wait_seconds": 86400}], "confirmed_percent": 90}
    schedules_on.api("POST", f"{actions}/create", body)
    schedules_on.api("POST", f"{actions}/pause", {"flag": "new-ui"})
    schedules_on.api("PUT", "/v1/flags/new-ui/freeze")
    app.sign_in(path="flags/new-ui", heading="new-ui")
    schedule = app.page.get_by_role("region", name="Schedules").get_by_role("listitem", name="All devices")
    expect(schedule).to_contain_text("Paused")
    # The plugin refuses a resume while the flag is frozen, so none is offered: only the menu
    # that holds Stop.
    expect(schedule.get_by_role("button")).to_have_count(1)
    expect(schedule.get_by_role("button", name="Actions for new-ui")).to_be_visible()


def test_the_schedules_page_offers_no_resume_on_a_frozen_flag(app, schedules_on):
    actions = "/v1/plugins/rollout-schedules/actions"
    body = {"flag": "new-ui", "steps": [{"percent": 25, "wait_seconds": 86400}], "confirmed_percent": 90}
    schedules_on.api("POST", f"{actions}/create", body)
    schedules_on.api("POST", f"{actions}/pause", {"flag": "new-ui"})
    schedules_on.api("PUT", "/v1/flags/new-ui/freeze")
    sign_in(app)
    expect(app.row("new-ui")).to_contain_text("Paused")
    app.settle()
    expect(app.row("new-ui").get_by_role("button")).to_have_count(1)
    expect(app.row("new-ui").get_by_role("button", name="Actions for new-ui")).to_be_visible()
