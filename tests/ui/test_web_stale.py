"""The stale flags page of the web application (design/lifecycle.md, "Stale report")."""
from playwright.sync_api import expect

from people import VIEWER


def sign_in(app, **options):
    app.sign_in(path="stale", heading="Stale flags", **options)


def test_flags_are_measured_against_what_the_person_calls_stale(app, seeded):
    seeded.api("POST", "/v1/flags", {"name": "old-radio"})
    seeded.api("POST", "/v1/flags", {"name": "gone-radio"})
    seeded.api("PUT", "/v1/flags/gone-radio/state", {"state": "dropped"})
    seeded.api("PUT", "/v1/flags/old-radio/state", {"state": "kept"})
    sign_in(app)
    page, status = app.page, app.page.get_by_role("main").get_by_role("status")

    # With nothing typed no flag is stale: IoF has no default.
    expect(app.names()).to_have_text(["fast-boot", "gone-radio", "new-ui", "old-radio"])
    expect(status).to_have_text("4 flags")
    expect(app.row("new-ui")).to_contain_text("100% 2 of 2")
    expect(app.row("new-ui")).to_contain_text("1.4.0 (2)")
    expect(app.row("fast-boot")).to_contain_text("0% 0 of 1")
    expect(app.row("old-radio")).to_contain_text("Closed: kept")
    expect(app.row("gone-radio")).to_contain_text("Closed: dropped")
    app.check("nothing-asked")

    page.get_by_label("Closed as kept for").fill("0")
    expect(app.names()).to_have_text(["old-radio"])
    expect(app.row("old-radio")).to_contain_text("Closed 0 days or more")
    expect(status).to_have_text("1 of 4 flags are stale")

    page.get_by_label("At least").fill("100")
    expect(app.names()).to_have_text(["new-ui", "old-radio"])
    expect(app.row("new-ui")).to_contain_text("On at least 100%")
    page.get_by_label("At most").fill("0")
    expect(app.row("fast-boot")).to_contain_text("On at most 0%")
    app.check("stale")

    app.button("Show all flags").click()
    page.get_by_label("At most").fill("")
    expect(app.names()).to_have_text(["fast-boot", "gone-radio", "new-ui", "old-radio"])
    app.button("Show stale flags").click()
    expect(app.names()).to_have_text(["new-ui", "old-radio"])

    # The URL holds what was asked, so the report can be sent to someone.
    app.settle()
    page.reload()
    expect(page.get_by_label("At least")).to_have_value("100")
    expect(app.names()).to_have_text(["new-ui", "old-radio"])

    for box in ["At least", "Closed as kept for"]:
        page.get_by_label(box).fill("")
    page.get_by_label("Not in version").fill("1.5.0")
    expect(status).to_have_text("4 of 4 flags are stale")
    expect(app.row("new-ui")).to_contain_text("Not in 1.5.0 or later")
    page.get_by_label("Not in version").fill("1.4.0")
    expect(app.names()).to_have_text(["gone-radio", "old-radio"])
    page.get_by_label("Not in version").fill("")
    page.get_by_label("Active for").fill("9000")
    expect(page.get_by_role("main")).to_contain_text("No flag is stale by this.")
    page.get_by_label("Closed as dropped for").fill("0")
    expect(page).to_have_url(f"{app.server.url}/stale?active=9000&dropped=0")
    expect(app.names()).to_have_text(["gone-radio"])
    expect(app.row("gone-radio")).to_contain_text("Closed 0 days or more")


def test_a_criterion_the_server_refuses_says_why(app, seeded):
    sign_in(app)
    app.watch.expect_refusal(f"{app.server.url}/api/v1/stale-flags?not_declared_from=newest", 400)
    app.page.get_by_label("Not in version").fill("newest")
    expect(app.page.get_by_role("alert")).to_contain_text("newest")
    app.check("refused")


def test_a_person_limited_to_a_group_has_its_devices_counted(app, seeded):
    sign_in(app, person=VIEWER)
    app.limit(VIEWER, {"role": "viewer", "groups": ["lab"], "own_flags": False})
    expect(app.row("new-ui")).to_contain_text("100% 1 of 1")


def test_a_person_who_may_not_read_devices_is_told_so(app, seeded):
    seeded.api("POST", "/v1/roles", {"name": "blind", "permissions": ["flags.create"]})
    sign_in(app, person=VIEWER)
    app.limit(VIEWER, {"role": "blind", "groups": None, "own_flags": False})
    expect(app.page.get_by_role("main")).to_contain_text("You can't see stale flags.")


def test_rows_keep_the_criteria_they_were_measured_by_until_the_next_answer(app, seeded):
    sign_in(app)
    page, held = app.page, []
    page.get_by_label("Active for").fill("0")
    expect(app.row("new-ui")).to_contain_text("Active 0 days or more")
    page.route("**/api/v1/stale-flags?*", lambda route: held.append(route))

    page.get_by_label("Active for").fill("9000")
    expect(page).to_have_url(f"{app.server.url}/stale?active=9000")

    expect(app.row("fast-boot")).to_contain_text("Active 0 days or more")
    expect(page.get_by_role("region", name="Report")).to_have_attribute("aria-busy", "true")
    for route in held:
        route.continue_()
    expect(page.get_by_role("main")).to_contain_text("No flag is stale by this.")
    expect(page.get_by_role("region", name="Report")).to_have_attribute("aria-busy", "false")


def test_a_number_that_is_not_whole_says_so_and_measures_nothing(app, seeded):
    sign_in(app)
    page = app.page
    for typed in ["1.5", "-5"]:
        page.get_by_label("Active for").fill(typed)
        expect(page.get_by_role("alert")).to_have_text(f"“{typed}” is not a whole number.")
        expect(page.get_by_label("Active for")).to_have_value(typed)
        expect(app.names()).to_have_count(0)
    app.check("not-whole")
    page.get_by_label("Active for").fill("0")
    expect(page.get_by_role("alert")).to_have_count(0)
    expect(app.names()).to_have_text(["fast-boot", "new-ui"])


def test_the_fleet_is_not_measured_again_on_a_timer(app, seeded):
    app.page.clock.install()
    sign_in(app)
    expect(app.names()).to_have_count(2)
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    app.page.clock.fast_forward("01:00")
    app.settle()
    assert [url for url in asked if "/stale-flags" in url] == []
