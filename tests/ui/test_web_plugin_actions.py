"""The forms the web application makes of a plugin's actions, on the plugin's own place in the
project and on a flag's page, from what the plugin describes. The probe plugin has an action of
each placement and a field of each kind, and one whose choices its action `places` lists. Its
guide's title, "The probe plugin", names its place."""
import base64

import pytest
from playwright.sync_api import expect

from people import VIEWER


@pytest.fixture
def probe_on(seeded, component):
    """The probe plugin installed, granted the default project and on."""
    wasm = component.with_name("iof_plugin_probe.wasm").read_bytes()
    seeded.api("POST", "/v1/plugins", {"name": "probe", "component": base64.b64encode(wasm).decode()})
    seeded.api("PUT", "/v1/plugins/probe/grant", {"projects": ["default"], "level": "project_admin"})
    seeded.api("PUT", "/v1/plugins/probe/enabled", {"enabled": True})
    return seeded


def action(app, name):
    return app.page.get_by_role("region", name=name, exact=True)


def result(app, name):
    return app.page.get_by_role("region", name=f"Result of {name}", exact=True)


PROBE = "The probe plugin"


def rail(app):
    return app.page.get_by_role("navigation", name="Pages")


def test_an_action_that_changes_nothing_runs_from_the_plugins_place(app, probe_on):
    app.sign_in()
    # Its place is under Release, after the built-in pages, named by its guide's title.
    release = rail(app).get_by_role("list").first
    expect(release.get_by_role("listitem")).to_have_text(["Flags", "Flag templates", "Stale flags", PROBE])
    release.get_by_role("link", name=PROBE, exact=True).click()
    app.heading(PROBE)
    expect(rail(app).locator("[aria-current=page]")).to_have_text([PROBE])
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("The probe runs the commands its settings hold")
    expect(main).to_contain_text("4 actions")
    # Those of a flag's page are not here.
    expect(main.get_by_role("heading", level=3)).to_have_text(["look", "change", "places", "regroup"])
    look = action(app, "look")
    expect(look).to_contain_text("Says who asked and what, for an operator who reads")
    expect(look).to_contain_text("Reads only")
    expect(action(app, "change")).to_contain_text("Changes what it holds")
    app.check("actions")

    look.get_by_role("button", name="Run").click()
    # It changes nothing, so it asks nothing first.
    expect(app.dialog()).to_have_count(0)
    shown = result(app, "look")
    expect(shown).to_contain_text("Action")
    expect(shown).to_contain_text("look")
    expect(shown).to_contain_text("Ada Admin")
    app.check("look")

    app.page.get_by_role("link", name="Read its guide").click()
    app.heading(PROBE)
    expect(app.page).to_have_url(f"{app.server.url}/docs/plugins/probe")


def test_the_palette_goes_to_a_plugins_place(app, probe_on):
    app.sign_in()
    app.page.keyboard.press("Control+k")
    palette = app.page.get_by_role("dialog", name="Command palette")
    expect(palette.get_by_role("combobox")).to_be_focused()
    app.page.keyboard.type("probe")
    palette.get_by_role("group", name="Pages", exact=True).get_by_role("option", name=PROBE).click()
    app.heading(PROBE)


def test_a_plugin_turned_off_leaves_a_note_and_no_entry(app, probe_on):
    app.sign_in(path="p/probe", heading=PROBE)
    probe_on.api("PUT", "/v1/plugins/probe/enabled", {"enabled": False})
    app.open("p/probe")
    app.heading(PROBE)
    expect(app.page.get_by_role("main")).to_contain_text("The probe plugin is not on in this project, so it offers nothing here.")
    app.settle()
    expect(rail(app).get_by_text(PROBE)).to_have_count(0)
    app.check("off")


def test_rollout_schedules_offers_its_actions_on_its_own_pages_alone(app, schedules_on):
    app.sign_in()
    release = rail(app).get_by_role("list").first
    expect(release.get_by_role("listitem")).to_have_text(["Flags", "Flag templates", "Stale flags", "Rollout schedules"])
    app.open("p/rollout-schedules")
    app.heading("Rollout schedules")
    expect(app.page.get_by_role("main")).to_contain_text("offers its actions on pages of its own")
    expect(app.page.get_by_role("main").get_by_role("button", name="Run")).to_have_count(0)
    app.check("own-pages")


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_an_action_on_a_flags_page_takes_a_field_of_each_kind(app, probe_on):
    app.sign_in(path="flags/new-ui", heading="new-ui")
    tune = action(app, "tune")
    # The flag is the page's, and no field.
    expect(tune.get_by_label("Flag", exact=True)).to_have_count(0)
    expect(tune.get_by_label("Note", exact=True)).to_have_value("hello")
    expect(tune.get_by_label("Count", exact=True)).to_have_value("3")
    expect(tune.get_by_label("Speed", exact=True)).to_have_value("slow")
    expect(tune).to_contain_text("Any words")

    tune.get_by_role("combobox", name="Group").fill("lab")
    tune.get_by_label("Note", exact=True).fill("hi there")
    tune.get_by_label("Count", exact=True).fill("5")
    tune.get_by_label("Share", exact=True).fill("0.5")
    tune.get_by_label("Loud", exact=True).check()
    tune.get_by_label("Speed", exact=True).select_option("fast")
    # Its choices are what the plugin's reading action lists, by label.
    place = tune.get_by_label("Place", exact=True)
    expect(place.locator("option")).to_have_text(["Not set", "Everywhere"])
    place.select_option(label="Everywhere")
    tune.get_by_role("combobox", name="Other flag").fill("fast-boot")
    tune.get_by_role("button", name="Add to Tags").click()
    tune.get_by_role("button", name="Add to Tags").click()
    tune.get_by_label("Tags 1", exact=True).fill("red")
    tune.get_by_label("Tags 2", exact=True).fill("blue")
    tune.get_by_role("button", name="Remove Tags 2").click()
    tune.get_by_role("button", name="Add to Steps").click()
    step = tune.get_by_role("group", name="Steps 1")
    step.get_by_label("Wait", exact=True).fill("60")
    app.check("filled")

    # A required field left blank is named, and nothing is sent.
    tune.get_by_role("button", name="Run").click()
    expect(tune.get_by_role("alert")).to_contain_text("Percent needs a value.")
    expect(app.dialog()).to_have_count(0)
    step.get_by_label("Percent", exact=True).fill("10")

    tune.get_by_role("button", name="Run").click()
    dialog = app.dialog()
    expect(dialog).to_contain_text("Run tune on new-ui")
    expect(dialog).to_contain_text("Takes a field of each kind, on a flag's page")
    expect(dialog).to_contain_text("hi there")
    app.check("confirm")
    app.confirm("Run")

    shown = result(app, "tune")
    expect(shown).to_contain_text("Ada Admin")
    expect(shown.get_by_role("region", name="steps")).to_contain_text("60")
    for said in ["new-ui", "lab", "hi there", "fast-boot", "red", "fast", "everywhere"]:
        expect(shown).to_contain_text(said)
    expect(shown).not_to_contain_text("blue")
    app.check("tune")


def test_a_refused_action_says_why_and_keeps_what_was_typed(app, probe_on):
    probe_on.api("PUT", "/v1/plugins/probe/settings", {"settings": {"on_act": "error the probe says no"}})
    app.sign_in(path="flags/new-ui", heading="new-ui")
    tune = action(app, "tune")
    tune.get_by_label("Count", exact=True).fill("7")
    tune.get_by_role("button", name="Run").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/plugins/probe/actions/tune", 400)
    app.dialog().get_by_role("button", name="Run").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("the probe says no")
    app.check("refused")
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(tune.get_by_label("Count", exact=True)).to_have_value("7")
    expect(result(app, "tune")).to_have_count(0)


def test_a_viewer_is_offered_only_what_reads(app, probe_on):
    app.sign_in(person=VIEWER, path="p/probe", heading=PROBE)
    expect(app.page.get_by_role("main").get_by_role("heading", level=3)).to_have_text(["look", "places"])
    action(app, "look").get_by_role("button", name="Run").click()
    expect(result(app, "look")).to_contain_text("Vic")
    app.open("flags/new-ui")
    app.heading("new-ui")
    app.settle()
    expect(action(app, "tune")).to_have_count(0)


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_the_create_form_offers_the_projects_schedule_templates_from_the_description_alone(app, schedules_on):
    schedule_template = {"name": "standard", "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}], "confirmed_percent": 90}
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/schedule-template-create", schedule_template)
    app.sign_in(path="flags/new-ui", heading="new-ui")
    create = action(app, "create")
    picked = create.get_by_label("Schedule template", exact=True)
    expect(picked.locator("option")).to_have_text(["Not set", "standard"])
    picked.select_option("standard")
    app.check("schedule-template")

    create.get_by_role("button", name="Run").click()
    expect(app.dialog()).to_contain_text("standard")
    app.confirm("Run")
    expect(result(app, "create")).to_contain_text("standard")
