"""The change log page of the web application (design/ui.md, "Pages"): every change in words,
with what was recorded on request, searched, filtered and paged by the server."""
import pytest
from playwright.sync_api import expect

from people import VIEWER


def sign_in(app, **options):
    app.sign_in(path="change-log", heading="Change log", **options)


def newest(app):
    return app.page.locator("tbody tr").first


@pytest.fixture
def busy(seeded):
    """A change of each kind a project's log has many of."""
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "site"})
    seeded.api("PUT", "/v1/devices/sensor-1/fields", {"fields": {"site": "oslo"}})
    seeded.api("POST", "/v1/groups", {"name": "north"})
    seeded.api("PUT", "/v1/groups/north/match", {"match": {"site": "oslo"}})
    seeded.api("POST", "/v1/teams", {"name": "Modem", "provider_group": "modem-devs"})
    seeded.api("PUT", "/v1/flags/new-ui/owners/team/1")
    seeded.api("DELETE", "/v1/flags/new-ui/owners/team/1")
    seeded.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "25%"})
    seeded.api("PUT", "/v1/flags/new-ui/disable")
    key = seeded.api("POST", "/v1/keys", {"name": "old-script", "kind": "operator", "role": "viewer", "groups": ["lab"]})
    seeded.api("DELETE", f"/v1/keys/{key['id']}")
    return seeded


def test_each_change_is_said_in_words_with_its_detail_on_request(app, busy):
    sign_in(app)

    rows = app.page.locator("tbody tr")
    expect(newest(app)).to_contain_text("seed")
    for at, words in enumerate(
        [
            "revoked the key old-script",
            "created the key old-script with the role viewer, limited to lab",
            "disabled new-ui",
            "set new-ui to 25% of all devices",
            "removed the team Modem from the owners of new-ui",
            "made the team Modem an owner of new-ui",
            "created the team Modem, linked to the provider group modem-devs",
            "set the group north to the devices whose site is oslo",
            "created the group north",
            "set the fields of the device sensor-1 to site = oslo",
            "created the device field site",
        ]
    ):
        expect(rows.nth(at).get_by_role("cell").nth(2)).to_have_text(words)
    app.check("change-log")

    detail = newest(app).get_by_role("button", name="Detail of change")
    expect(detail).to_have_attribute("aria-expanded", "false")
    detail.click()
    expect(detail).to_have_attribute("aria-expanded", "true")
    recorded = rows.nth(1)
    expect(recorded).to_contain_text("revoke_key")
    expect(recorded).to_contain_text('"name": "old-script"')
    expect(recorded).to_contain_text("UTC")
    app.check("detail")
    detail.click()
    expect(recorded).not_to_contain_text("UTC")

    # What an entry names leads to its page.
    newest(app).page.get_by_role("link", name="north", exact=True).first.click()
    app.heading("north")


def test_the_log_is_searched_filtered_sorted_and_paged(app, busy):
    sign_in(app)
    page = app.page
    words = page.locator("tbody tr td:nth-child(3)")

    page.get_by_label("Flag", exact=True).fill("new-ui")
    page.get_by_label("Flag", exact=True).press("Enter")
    expect(words.first).to_have_text("disabled new-ui")
    expect(words.last).to_have_text("created the flag new-ui")
    assert page.url.endswith("/change-log?flag=new-ui")

    page.get_by_label("Action").select_option("Flag disabled")
    expect(words).to_have_text(["disabled new-ui"])

    page.get_by_label("Flag", exact=True).fill("fast-boot")
    page.get_by_label("Flag", exact=True).press("Enter")
    expect(page.get_by_role("main")).to_contain_text("No changes match.")
    app.check("no-match")

    page.get_by_label("Flag", exact=True).fill("")
    page.get_by_label("Action").select_option("")
    page.get_by_label("Search").fill("old-script")
    expect(words).to_have_count(2)
    page.get_by_label("Search").fill("")

    # The order turns round from the heading.
    expect(page.get_by_role("columnheader", name="When")).to_have_attribute("aria-sort", "descending")
    app.button("When").click()
    expect(words.first).to_have_text("created the flag new-ui")
    app.button("When").click()
    expect(words.first).to_have_text("revoked the key old-script")

    for number in range(50):
        busy.api("POST", "/v1/groups", {"name": f"site-{number:02}"})
    app.settle()
    page.reload()
    expect(app.shown()).to_contain_text("50 of ")
    app.button("Next").click()
    expect(words.first).to_have_text("revoked the key old-script")
    app.button("Previous").click()
    expect(words.first).to_have_text("created the group site-49")


def test_the_log_is_narrowed_to_one_person(app, seeded):
    sign_in(app)
    app.open("flags/new-ui")
    app.heading("new-ui")
    app.button("Disable").click()
    app.confirm("Disable")

    # The flag's page leads to its part of the log.
    expect(app.page.get_by_role("main")).to_contain_text("Ada Admin disabled the flag")
    app.settle()
    app.page.get_by_role("link", name="Open in the change log").click()
    app.heading("Change log")
    expect(newest(app)).to_contain_text("disabled new-ui")
    expect(app.page.get_by_label("Flag", exact=True)).to_have_value("new-ui")
    expect(app.page.locator("tbody tr")).to_have_count(3)

    newest(app).get_by_role("button", name="Ada Admin").click()
    expect(app.page.get_by_label("Who")).to_have_value("Ada Admin")
    expect(app.page.locator("tbody tr")).to_have_count(1)
    app.page.get_by_label("Who").fill("seed")
    app.page.get_by_label("Who").press("Enter")
    expect(app.page.locator("tbody tr")).to_have_count(2)


def test_a_viewer_reads_the_log_and_a_person_limited_to_groups_does_not(app, seeded):
    sign_in(app, person=VIEWER)
    expect(newest(app)).to_contain_text("created the key ci-script with the role operator")
    app.settle()

    app.limit(VIEWER, {"role": "viewer", "groups": ["lab"], "own_flags": False})
    expect(app.page.get_by_role("main")).to_contain_text("You can't see the change log.")
    pages = app.page.get_by_role("navigation", name="Pages")
    expect(pages.get_by_text("Change log")).to_have_count(0)
    app.check("limited")


def test_only_the_newest_changes_are_read_again_on_a_timer(app, seeded):
    app.page.clock.install()
    sign_in(app)
    asked = []
    app.page.on("request", lambda request: asked.append(request.url.split("/api", 1)[-1]))

    def after_a_minute():
        app.settle()
        asked.clear()
        app.page.clock.fast_forward("01:00")
        app.settle()
        # What a list would read: the log, and the suggestions of its filters.
        return [url for url in asked if url.startswith(("/v1/change-log", "/v1/flags", "/v1/people"))]

    again = after_a_minute()
    assert again and all(url.startswith("/v1/change-log") for url in again), again

    app.page.get_by_label("Search").fill("new-ui")
    app.page.clock.fast_forward(1000)
    expect(app.page).to_have_url(f"{app.server.url}/change-log?q=new-ui")
    assert after_a_minute() == []


def test_an_import_is_one_change_that_each_flag_it_changed_holds(app, seeded):
    file = {"version": 1, "flags": [{"name": "new-ui", "description": "A"}, {"name": "fast-boot", "description": "B"}]}
    seeded.api("POST", "/v1/import", file)
    sign_in(app)
    expect(newest(app)).to_contain_text("imported a file that made 2 changes")
    app.open("flags/new-ui")
    app.heading("new-ui")
    history = app.page.get_by_role("list", name="History", exact=True)
    expect(history.get_by_role("listitem").first).to_contain_text("seed imported a file that changed the flag")
