"""The Standards page of the web application (design/ui.md, "Standards", IOF-404): how a project
ships flags, from its standing exclusions (IOF-400), which are added and removed here, to its
flag templates, the decision hooks that approve a change and its schedule templates."""
import base64

import pytest
from playwright.sync_api import expect

from conftest import turn_on_schedules
from people import EDITOR, VIEWER
from server import ON_TRIAL, REVERTED


def sign_in(app, **options):
    app.sign_in(path="standards", heading="Standards", **options)


def part(app, title):
    return app.page.get_by_role("region", name=title, exact=True)


def row(app, title, name):
    """The row of `name` in the part `title`: a name can show in another part too, such as a
    flag template's in a schedule template's Chosen in."""
    return part(app, title).locator("tbody tr").filter(has=app.page.get_by_text(name, exact=True))


def detail(app, action):
    """The latest entry of `action` in the change log, as the person's."""
    by, logged = app.logged(action)
    assert by == "Ada Admin"
    return logged


def hold_old_menu(seeded):
    """A flag closed as kept that the device in lab declares, beside the seeded ones."""
    seeded.api("POST", "/v1/flags", {"name": "old-menu"})
    seeded.check_in("sensor-1", ["new-ui", "fast-boot", "old-menu"], {"new-ui": ON_TRIAL, "fast-boot": REVERTED})
    seeded.api("PUT", "/v1/flags/old-menu/state", {"state": "kept"})


def cautious(server):
    """A schedule template, and a flag template whose rollout chooses it."""
    steps = [{"percent": 10, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}]
    body = {"name": "cautious", "steps": steps, "confirmed_percent": 95, "revert_limit": 20}
    server.api("POST", "/v1/plugins/rollout-schedules/actions/schedule-template-create", body)
    server.api("POST", "/v1/plugins/rollout-schedules/actions/schedule-template-create", {**body, "name": "standard"})
    rollout = [{"plugin": "rollout-schedules", "name": "rollout", "value": {"schedule_template": "cautious"}}]
    template = {"name": "sensing-feature", "settings": {"groups": {"lab": "on"}}, "attachments": rollout}
    server.api("POST", "/v1/flag-templates", template)
    server.api("POST", "/v1/flag-templates", {"name": "restart-required", "description": "Needs a restart"})


def test_the_page_shows_how_the_project_ships_flags_part_by_part(app, schedules_on, component):
    seeded = schedules_on
    seeded.api("PUT", "/v1/standing-exclusions/lab", {"why": "Bench rigs run test firmware"})
    cautious(seeded)
    seeded.api("PUT", "/v1/flag-template-requirement", {"required": True})
    seeded.api("POST", "/v1/decision-hooks", {"url": "https://review.example.net/iof", "timeout_ms": 5000, "on_no_answer": "deny"})
    gate = base64.b64encode(component.read_bytes()).decode()
    seeded.api("POST", "/v1/plugins", {"name": "gate", "component": gate})
    seeded.api("PUT", "/v1/plugins/gate/grant", {"projects": ["default"], "decision_hook": {"on_no_answer": "allow"}})
    seeded.api("PUT", "/v1/plugins/gate/enabled", {"enabled": True})
    sign_in(app)

    # Standards comes first under Govern.
    govern = app.page.get_by_role("navigation", name="Pages").get_by_role("link")
    expect(govern.filter(has_text="Standards")).to_have_attribute("aria-current", "page")

    strip = app.page.get_by_role("definition")
    expect(strip).to_have_text(["1 device in lab", "A template, always", "2 decision hooks", "2 schedule templates"])

    exclusions = part(app, "Standing exclusions")
    expect(exclusions).to_contain_text("Together they hold 1 device.")
    # The seed key added it, through the API.
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("Added by seed")
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("Bench rigs run test firmware")
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("2 flags")

    templates = part(app, "Flag templates")
    expect(templates).to_contain_text("Required Every new flag, an import's too, is created from one of these templates.")
    expect(row(app, "Flag templates", "sensing-feature")).to_contain_text("Group lab: on")
    expect(row(app, "Flag templates", "sensing-feature")).to_contain_text("Schedule template cautious")
    # The Rollout column shows the rollout, so what the template gives leaves it out.
    expect(row(app, "Flag templates", "sensing-feature")).not_to_contain_text("Attachments")
    expect(row(app, "Flag templates", "sensing-feature").get_by_role("img", name="10% for 1 day, then 100%")).to_be_visible()
    expect(row(app, "Flag templates", "restart-required")).to_contain_text("None: a schedule created for its flags is given its steps")

    approval = part(app, "Approval")
    expect(approval).to_contain_text("2 decision hooks approve each change that can turn a flag on.")
    expect(row(app, "Approval", "https://review.example.net/iof")).to_contain_text("5,000 ms")
    expect(row(app, "Approval", "https://review.example.net/iof")).to_contain_text("Refuse the change")
    plugin = row(app, "Approval", 'The decision hook of the plugin "gate"')
    expect(plugin).to_contain_text("Granted to the project as a decision hook")
    expect(plugin).to_contain_text("Allow the change")
    # A hook opens its page, and the plugin granted as one has none.
    hook = row(app, "Approval", "https://review.example.net/iof").get_by_role("link", name="https://review.example.net/iof")
    expect(hook).to_have_attribute("href", "/decision-hooks/1")
    expect(plugin.get_by_role("link")).to_have_count(0)
    expect(approval.get_by_role("list", name="Asked first")).to_contain_text("Removing a standing exclusion")
    expect(approval.get_by_role("list", name="Never asked: these only move devices toward off, or grant access")).to_contain_text(
        "Adding a standing exclusion"
    )

    # Which flag templates choose a schedule template is the plugin's own answer.
    schedules = part(app, "Schedule templates").locator("tbody tr")
    cautious_row = schedules.filter(has=app.page.get_by_text("cautious", exact=True))
    expect(cautious_row).to_contain_text("95% must confirm · pauses past 20 reverts")
    expect(cautious_row).to_contain_text("sensing-feature")
    expect(schedules.filter(has=app.page.get_by_text("standard", exact=True))).to_contain_text("No flag template")
    app.check("standards")

    # Each part leads to where it is changed.
    templates.get_by_role("link", name="Project settings").click()
    app.heading("Project settings")
    app.page.go_back()
    approval.get_by_role("link", name="Decision hooks").click()
    app.heading("Decision hooks")


def test_a_fresh_project_shows_each_part_empty_with_what_to_do_first(app, server, component):
    turn_on_schedules(server, component)
    sign_in(app)
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("This project has none of them yet; each part says what to do first.")
    expect(app.page.get_by_role("definition")).to_have_count(0)

    # With no group, no exclusion can be added, and the part says to create a group first.
    expect(app.button("Add exclusion")).to_be_disabled()
    exclusions = part(app, "Standing exclusions")
    expect(exclusions).to_contain_text("No standing exclusions, and no groups yet. Create a group in Groups")
    expect(part(app, "Flag templates")).to_contain_text("Not required New flags can be created with or without a template.")
    expect(part(app, "Flag templates")).to_contain_text("No flag templates.")
    expect(part(app, "Approval")).to_contain_text("Nothing approves changes yet.")
    expect(part(app, "Schedule templates")).to_contain_text("No schedule templates.")
    app.check("standards-fresh")

    for start, heading in [("Create flag template", "Flag templates"), ("Register decision hook", "Decision hooks"), ("Create schedule template", "Schedule templates")]:
        main.get_by_role("link", name=start).click()
        app.heading(heading)
        app.page.go_back()
        app.heading("Standards")
    exclusions.get_by_role("link", name="Groups").last.click()
    app.heading("Groups")


@pytest.mark.changes("PUT /v1/standing-exclusions/{group}")
def test_a_standing_exclusion_is_added_after_what_it_turns_off_is_shown(app, seeded):
    hold_old_menu(seeded)
    sign_in(app)
    exclusions = part(app, "Standing exclusions")
    expect(exclusions).to_contain_text("No standing exclusions. Every flag reaches every device its settings take in.")

    app.button("Add exclusion").click()
    dialog = app.dialog()
    dialog.get_by_label("Group", exact=True).fill("lab")
    expect(dialog).to_contain_text("The group holds 1 device. Adding it turns 2 flags off for it at its next check-in.")
    each = dialog.get_by_role("list", name="What it does to each flag")
    expect(each).to_contain_text("new-ui: Turns it off for 1 device, including 1 that the standing exclusion lab holds.")
    expect(each).to_contain_text("old-menu (closed as kept): Turns it off for 1 device")
    expect(dialog).to_contain_text("old-menu is closed as kept: a flag closed as kept stays off on these devices only while their firmware")
    # It needs a note of why.
    expect(dialog.get_by_role("button", name="Add")).to_be_disabled()
    dialog.get_by_label("Why", exact=True).fill("Bench rigs run test firmware")
    app.check("add-preview")
    app.confirm("Add")

    expect(row(app, "Standing exclusions", "lab")).to_contain_text("Bench rigs run test firmware")
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("Added by Ada Admin")
    assert detail(app, "add_standing_exclusion") == {"group": "lab", "why": "Bench rigs run test firmware"}
    # The count of flags it keeps from closing as kept is the server's: old-menu is closed already.
    listed = seeded.api("GET", "/v1/standing-exclusions")
    held = listed["standing_exclusions"][0]
    assert (listed["devices"], held["devices"], held["keeps_open"]) == (1, 1, 2)
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("2 flags")
    expect(exclusions).to_contain_text("Together they hold 1 device.")
    app.check("added")

    # A group that is one already is not added again.
    app.button("Add exclusion").click()
    dialog.get_by_label("Group", exact=True).fill("lab")
    expect(dialog.get_by_role("alert")).to_contain_text("The group lab is a standing exclusion already.")
    dialog.get_by_role("button", name="Cancel").click()

    # The flag's page and the device's say what holds them off, and lead back here.
    app.open("flags/new-ui")
    app.heading("new-ui")
    expect(app.page.get_by_role("list", name="Targeting rules")).to_contain_text("The project's standing exclusions keep it off for 1 device in lab")
    app.open("devices/sensor-1")
    app.heading("sensor-1")
    expect(app.page.get_by_role("main")).to_contain_text("The standing exclusion lab holds it, so every flag is off here")
    expect(app.row("new-ui")).to_contain_text("The standing exclusion lab holds it")
    app.page.get_by_role("link", name="See the standing exclusions").click()
    app.heading("Standards")


@pytest.mark.changes("DELETE /v1/standing-exclusions/{group}")
def test_a_standing_exclusion_is_removed_once_the_decision_hooks_allow_it(app, seeded):
    seeded.api("PUT", "/v1/standing-exclusions/lab", {"why": "Bench rigs run test firmware"})
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    hook = seeded.api("POST", "/v1/decision-hooks", {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"})
    sign_in(app)
    dialog = app.dialog()

    app.button("Remove lab").click()
    expect(dialog).to_contain_text("The group holds 1 device. Removing it turns 1 flag on for it at its next check-in.")
    expect(dialog.get_by_role("list", name="What it does to each flag")).to_contain_text(
        "new-ui: Turns it on for 1 device, including 1 that the standing exclusion lab holds."
    )
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("remove-preview")

    # The hook's denial is shown with the API's words, and nothing is removed.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/standing-exclusions/lab")
    dialog.get_by_role("button", name="Remove").click()
    refused = dialog.get_by_role("alert")
    expect(refused).to_contain_text("the decision hook 1 (https://127.0.0.1:1) gave no decision (")
    expect(refused).to_contain_text("and its rule for that is to deny")
    app.check("remove-refused")
    dialog.get_by_role("button", name="Cancel").click()
    expect(row(app, "Standing exclusions", "lab")).to_be_visible()

    seeded.api("DELETE", f"/v1/decision-hooks/{hook['id']}")
    app.page.reload()
    app.button("Remove lab").click()
    app.confirm("Remove")
    expect(part(app, "Standing exclusions")).to_contain_text("No standing exclusions. Every flag reaches every device")
    expect(app.button("Add exclusion")).to_be_enabled()
    app.check("removed")
    assert detail(app, "remove_standing_exclusion") == {"group": "lab", "why": "Bench rigs run test firmware"}

    # History says both, naming the group with a link to it.
    app.open("history")
    app.heading("History")
    log = app.page.get_by_role("main")
    expect(log).to_contain_text("made the group lab a standing exclusion: Bench rigs run test firmware")
    expect(log).to_contain_text("removed the standing exclusion of the group lab, which was: Bench rigs run test firmware")
    expect(log.get_by_role("link", name="lab", exact=True).first).to_be_visible()


def test_anyone_with_a_role_reads_the_page_and_only_a_project_admin_changes_or_sees_the_hooks(app, seeded):
    seeded.api("PUT", "/v1/standing-exclusions/lab", {"why": "Bench rigs run test firmware"})
    seeded.api("POST", "/v1/decision-hooks", {"url": "https://review.example.net/iof", "timeout_ms": 5000, "on_no_answer": "deny"})
    sign_in(app, person=VIEWER)
    exclusions, approval = part(app, "Standing exclusions"), part(app, "Approval")
    expect(exclusions).to_contain_text("Bench rigs run test firmware")
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("2 flags")
    app.settle()
    expect(app.button("Add exclusion")).to_have_count(0)
    expect(app.button("Remove lab")).to_have_count(0)
    # A person who may not read the hooks is shown what is asked, and not who asks it.
    expect(approval).to_contain_text("Only the project's admins see which services approve changes.")
    expect(approval).not_to_contain_text("review.example.net")
    expect(approval.get_by_role("link", name="Decision hooks")).to_have_count(0)
    expect(approval.get_by_role("list", name="Asked first")).to_be_visible()
    # With the rollout schedules plugin off, the page has no part for it.
    expect(part(app, "Schedule templates")).to_have_count(0)
    app.check("viewer")

    # An editor reads the same, and changes none of it.
    app.give(VIEWER, "editor")
    expect(exclusions).to_contain_text("Bench rigs run test firmware")
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("2 flags")
    app.settle()
    expect(app.button("Add exclusion")).to_have_count(0)
    expect(app.button("Remove lab")).to_have_count(0)
    expect(approval).to_contain_text("Only the project's admins see which services approve changes.")

    app.give(VIEWER, "project_admin")
    expect(app.button("Add exclusion")).to_be_enabled()
    expect(app.button("Remove lab")).to_have_count(1)
    expect(row(app, "Approval", "https://review.example.net/iof")).to_contain_text("Refuse the change")


def test_an_editor_reads_the_standards_and_changes_none(app, seeded):
    seeded.api("PUT", "/v1/standing-exclusions/lab", {"why": "Bench rigs run test firmware"})
    seeded.api("POST", "/v1/decision-hooks", {"url": "https://review.example.net/iof", "timeout_ms": 5000, "on_no_answer": "deny"})
    sign_in(app, person=EDITOR)
    exclusions, approval = part(app, "Standing exclusions"), part(app, "Approval")
    expect(exclusions).to_contain_text("Bench rigs run test firmware")
    # Anyone who reads devices is told how many each holds.
    expect(row(app, "Standing exclusions", "lab")).to_contain_text("2 flags")
    app.settle()
    expect(app.button("Add exclusion")).to_have_count(0)
    expect(app.button("Remove lab")).to_have_count(0)
    expect(approval).to_contain_text("Only the project's admins see which services approve changes.")
    expect(approval).not_to_contain_text("review.example.net")
    app.check("editor")
