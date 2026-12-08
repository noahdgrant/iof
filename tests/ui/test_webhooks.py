"""Webhooks: an admin registers an endpoint, sees what was sent to it, and removes it."""
from playwright.sync_api import expect


def test_webhooks(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Webhooks")
    ui.shot("no-webhooks")

    # Nothing listens on port 1, so what is sent there fails.
    page.get_by_label("https URL").fill("https://127.0.0.1:1/iof")
    page.get_by_label("flag.killed").check()
    page.get_by_role("button", name="Review").click()
    ui.confirm("register", "Register the webhook https://127.0.0.1:1/iof for flag.killed.")
    ui.heading("New webhook")
    secret = page.locator("code")
    expect(secret).to_contain_text("whsec_")
    ui.shot("new-webhook", mask=[secret])

    page.get_by_role("link", name="Back to webhooks").click()
    ui.shot("webhook-listed")

    ui.server.api("PUT", "/v1/flags/new-ui/kill")
    page.get_by_role("link", name="Deliveries").click()
    ui.heading("Deliveries of webhook 1")
    # The server sends from its queue on its own, so the page is read again until it has.
    for _ in range(50):
        if ui.row("failed").count():
            break
        page.wait_for_timeout(200)
        page.reload()
    expect(ui.row("failed")).to_contain_text("cannot reach the receiver")
    ui.shot("delivery-failed")

    page.get_by_role("link", name="Back to webhooks").click()
    page.get_by_role("button", name="Remove").click()
    ui.confirm("remove", "Remove the webhook 1")
    expect(page.get_by_role("main")).to_contain_text("No webhooks yet.")
