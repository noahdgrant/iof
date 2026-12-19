"""The webhooks page and a webhook's page of the web application (design/ui.md, "Pages")."""
import re

import pytest
from playwright.sync_api import expect

from people import ADMIN, VIEWER
from server import Server

URL = "https://127.0.0.1:1/iof"


def sign_in(app, **options):
    app.sign_in(path="webhooks", heading="Webhooks", **options)


@pytest.mark.changes("POST /v1/webhooks")
def test_a_webhook_is_registered_and_its_secret_shown_once(app, seeded):
    sign_in(app)
    expect(app.page.get_by_role("main")).to_contain_text("No webhooks yet.")
    app.check("no-webhooks")

    app.button("Register").click()
    dialog = app.dialog()
    expect(dialog.get_by_label("URL")).to_be_focused()
    register = dialog.get_by_role("button", name="Register")
    dialog.get_by_label("URL").fill("ftp://127.0.0.1/iof")
    # It gets nothing until an event is chosen.
    expect(register).to_be_disabled()
    dialog.get_by_label("flag.disabled").check()
    dialog.get_by_label("device.flag_reverted").check()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/webhooks", 400)
    register.click()
    expect(dialog.get_by_role("alert")).to_contain_text("https")
    app.check("register-refused")
    dialog.get_by_label("URL").fill(URL)
    register.click()

    secret = dialog.get_by_label("Value")
    expect(secret).to_have_value(re.compile(r"whsec_\S{20,}"))
    value = secret.input_value()
    app.check("secret", mask=[secret])
    app.page.context.grant_permissions(["clipboard-read", "clipboard-write"])
    dialog.get_by_role("button", name="Copy").click()
    expect(dialog.get_by_role("status")).to_have_text("Copied.")
    assert app.page.evaluate("navigator.clipboard.readText()") == value
    dialog.get_by_role("button", name="Done").click()
    expect(app.dialog()).to_have_count(0)

    # It is nowhere on the page any more, nor once the page is read again.
    expect(app.row(URL)).to_contain_text("flag.disabled, device.flag_reverted")
    assert value not in app.page.content()
    app.settle()
    app.page.reload()
    expect(app.row(URL)).to_be_visible()
    assert value not in app.page.content()
    by, detail = app.logged("create_webhook")
    assert (by, detail["events"]) == ("Ada Admin", ["flag.disabled", "device.flag_reverted"])
    app.check("webhooks")


@pytest.mark.changes("PUT /v1/webhooks/{id}", "DELETE /v1/webhooks/{id}")
def test_a_webhook_shows_its_deliveries_and_is_changed_and_removed(app, seeded):
    # Nothing listens on port 1, so what is sent there fails.
    seeded.api("POST", "/v1/webhooks", {"url": URL + "?token=hidden", "events": ["flag.disabled", "flag.enabled"]})
    sign_in(app)
    app.page.get_by_role("link", name=URL).click()
    # The title, which the browser's history keeps, holds no part that may be a token.
    app.heading("127.0.0.1:1")
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("Nothing has been sent yet.")
    app.check("no-deliveries")

    seeded.api("PUT", "/v1/flags/new-ui/disable")
    # The server sends from its queue on its own, and the page reads it again.
    deliveries = app.page.get_by_role("table", name="Deliveries", exact=True)
    expect(deliveries).to_contain_text("flag.disabled", timeout=20_000)
    expect(deliveries).to_contain_text("Failed", timeout=30_000)
    expect(deliveries).to_contain_text("cannot reach the receiver")
    app.check("delivery-failed")

    app.button("Edit").click()
    dialog = app.dialog()
    # It starts with what is there.
    expect(dialog.get_by_label("URL")).to_have_value(URL + "?token=hidden")
    expect(dialog.get_by_label("flag.disabled")).to_be_checked()
    expect(dialog.get_by_label("flag.created")).not_to_be_checked()
    app.check("edit")
    dialog.get_by_label("URL").fill("https://hooks.example.net/iof")
    dialog.get_by_label("flag.disabled").uncheck()
    dialog.get_by_label("flag.created").check()
    app.confirm("Save")
    app.heading("hooks.example.net")
    expect(app.page.get_by_role("region", name="Webhook")).to_contain_text("https://hooks.example.net/iof")
    by, detail = app.logged("edit_webhook")
    assert (by, detail["url"], detail["events"]) == ("Ada Admin", "https://hooks.example.net", ["flag.created", "flag.enabled"])

    app.button("Delete").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("remove")
    app.confirm("Delete")
    app.heading("Webhooks")
    expect(app.page.get_by_role("heading", name="Webhooks", exact=True)).to_be_focused()
    expect(main).to_contain_text("No webhooks yet.")
    assert app.logged("delete_webhook") == ("Ada Admin", {"id": 1, "url": "https://hooks.example.net"})

    app.open("webhooks/1")
    app.heading("Webhook 1")
    expect(app.page.get_by_role("alert")).to_have_text("This project has no webhook 1.")


def test_the_form_says_that_the_webhook_changed_meanwhile(app, seeded):
    seeded.api("POST", "/v1/webhooks", {"url": URL, "events": ["plugin"]})
    app.sign_in(path="webhooks/1", heading="127.0.0.1:1")
    app.button("Edit").click()
    app.dialog().get_by_label("flag.disabled").check()
    app.settle()
    expect(app.dialog()).not_to_contain_text("changed since")
    seeded.api("PUT", "/v1/webhooks/1", {"url": URL, "events": ["plugin", "flag.created"]})
    expect(app.dialog()).to_contain_text("changed since you opened it", timeout=15_000)
    # What was typed stays.
    expect(app.dialog().get_by_label("flag.disabled")).to_be_checked()


def test_a_new_secret_is_shown_though_the_page_cannot_be_read_again(app, seeded):
    sign_in(app)
    app.button("Register").click()
    dialog = app.dialog()
    dialog.get_by_label("URL").fill(URL)
    dialog.get_by_label("plugin").check()
    app.settle()
    # Held, so that the reading never ends.
    app.page.route("**/api/v1/webhooks*", lambda route: None if route.request.method == "GET" else route.fallback())
    dialog.get_by_role("button", name="Register").click()
    expect(dialog.get_by_label("Value")).to_have_value(re.compile("whsec_"))
    app.page.unroute_all(behavior="ignoreErrors")


def test_a_webhook_is_the_projects_own(app, seeded):
    seeded.api("POST", "/v1/projects", {"name": "acme"})
    sign_in(app)
    app.limit(ADMIN, {"role": "admin", "groups": None, "own_flags": False}, project="acme")
    app.open("webhooks?project=acme")
    app.heading("Webhooks")
    app.button("Register").click()
    dialog = app.dialog()
    expect(dialog).to_contain_text("In the project acme")
    dialog.get_by_label("URL").fill(URL)
    dialog.get_by_label("plugin").check()
    dialog.get_by_role("button", name="Register").click()
    expect(dialog.get_by_label("Value")).to_be_visible()
    dialog.get_by_role("button", name="Done").click()
    app.page.get_by_role("link", name=URL).click()
    app.heading("127.0.0.1:1")
    assert len(seeded.api("GET", "/v1/webhooks", project="acme")["webhooks"]) == 1
    assert seeded.api("GET", "/v1/webhooks")["webhooks"] == []


def test_signing_in_returns_to_a_webhooks_page(app, seeded):
    seeded.api("POST", "/v1/webhooks", {"url": URL, "events": ["plugin"]})
    app.sign_in(path="webhooks/1", heading="127.0.0.1:1")


def test_only_an_admin_not_limited_to_groups_is_offered_webhooks(app, seeded):
    seeded.api("POST", "/v1/webhooks", {"url": URL, "events": ["plugin"]})
    app.sign_in(VIEWER)
    pages = app.page.get_by_role("navigation", name="Pages")
    for access in [
        {"role": "viewer", "groups": None, "own_flags": False},
        {"role": "admin", "groups": ["lab"], "own_flags": False},
    ]:
        app.limit(VIEWER, access)
        for path, heading in [("webhooks", "Webhooks"), ("webhooks/1", "Webhook 1")]:
            app.open(path)
            app.heading(heading)
            expect(app.page.get_by_role("main")).to_contain_text("Only the project's admins")
            expect(app.page.get_by_role("main").get_by_role("button")).to_have_count(0)
            expect(pages.get_by_role("link", name="Webhooks")).to_have_count(0)
    app.check("not-an-admin")

    # A limit to their own flags takes nothing of webhooks away.
    app.limit(VIEWER, {"role": "admin", "groups": None, "own_flags": True})
    app.settle()
    pages.get_by_role("link", name="Webhooks").click()
    expect(app.row(URL)).to_be_visible()


class TestWithWebhooksOff:
    @pytest.fixture
    def server(self, tmp_path):
        running = Server(tmp_path)
        running.api("POST", "/v1/webhooks", {"url": URL, "events": ["plugin"]})
        running.restart(without="webhooks")
        yield running
        running.close()

    def test_the_pages_say_so_and_offer_only_removal(self, app):
        sign_in(app, person=ADMIN)
        main = app.page.get_by_role("main")
        expect(main).to_contain_text("Webhooks are off on this server")
        expect(app.button("Register")).to_have_count(0)
        app.check("webhooks-off")
        app.page.get_by_role("link", name=URL).click()
        app.heading("127.0.0.1:1")
        expect(main).to_contain_text("Webhooks are off on this server")
        expect(app.button("Edit")).to_have_count(0)
        app.button("Delete").click()
        app.confirm("Delete")
        expect(main).to_contain_text("No webhooks yet.")
