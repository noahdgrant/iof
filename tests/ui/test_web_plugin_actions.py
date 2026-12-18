"""The forms the web application makes of a plugin's actions, on the plugin actions page and
on a flag's page, from what the plugin describes. The probe plugin has an action of each
placement and a field of each kind, and one whose choices its action `places` lists."""
import base64

import pytest
from playwright.sync_api import expect

from people import VIEWER


@pytest.fixture
def probe_on(seeded, component):
    """The probe plugin installed, granted the default project and on."""
    wasm = component.with_name("iof_plugin_probe.wasm").read_bytes()
    seeded.api("POST", "/v1/plugins", {"name": "probe", "component": base64.b64encode(wasm).decode()})
    seeded.api("PUT", "/v1/plugins/probe/grant", {"projects": ["default"], "role": "operator"})
    seeded.api("PUT", "/v1/plugins/probe/enabled", {"enabled": True})
    return seeded


def action(app, name):
    return app.page.get_by_role("region", name=name, exact=True)


def result(app, name):
    return app.page.get_by_role("region", name=f"Result of {name}", exact=True)


def test_an_action_that_changes_nothing_runs_from_the_plugin_actions_page(app, probe_on):
    app.sign_in(path="plugin-actions", heading="Plugin actions")
    probe = app.page.get_by_role("region", name="probe", exact=True)
    # Those of a flag's page are not here.
    expect(probe.get_by_role("heading", level=3)).to_have_text(["look", "change", "places", "regroup"])
    look = action(app, "look")
    expect(look).to_contain_text("Says who asked and what, for an operator who reads")
    app.check("actions")

    look.get_by_role("button", name="Run").click()
    # It changes nothing, so it asks nothing first.
    expect(app.dialog()).to_have_count(0)
    shown = result(app, "look")
    expect(shown).to_contain_text("Action")
    expect(shown).to_contain_text("look")
    expect(shown).to_contain_text("Ada Admin")
    app.check("look")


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
    app.sign_in(person=VIEWER, path="plugin-actions", heading="Plugin actions")
    expect(app.page.get_by_role("region", name="probe", exact=True).get_by_role("heading", level=3)).to_have_text(["look", "places"])
    app.open("flags/new-ui")
    app.heading("new-ui")
    app.settle()
    expect(action(app, "tune")).to_have_count(0)


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_the_start_form_offers_the_projects_presets_from_the_description_alone(app, schedules_on):
    preset = {"name": "standard", "steps": [{"percent": 50, "wait_seconds": 86400}, {"percent": 100, "wait_seconds": 0}], "confirmed_percent": 90}
    schedules_on.api("POST", "/v1/plugins/rollout-schedules/actions/preset-new", preset)
    app.sign_in(path="flags/new-ui", heading="new-ui")
    start = action(app, "start")
    picked = start.get_by_label("Preset", exact=True)
    expect(picked.locator("option")).to_have_text(["Not set", "standard"])
    picked.select_option("standard")
    app.check("preset")

    start.get_by_role("button", name="Run").click()
    expect(app.dialog()).to_contain_text("standard")
    app.confirm("Run")
    expect(result(app, "start")).to_contain_text("standard")
