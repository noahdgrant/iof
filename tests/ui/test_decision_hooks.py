"""Decision hooks: an admin registers one, changes it and removes it, and is shown why
one refused a change."""
from playwright.sync_api import expect


def test_decision_hooks(ui, seeded):
    ui.sign_in()
    page = ui.page
    ui.visit("Decision hooks")
    ui.shot("no-hooks")

    new = page.locator("form").filter(has=page.get_by_role("button", name="Review")).last
    new.get_by_label("https URL").fill("https://decide.example.net/iof")
    new.get_by_label("timeout in ms").fill("2000")
    new.get_by_label("With no answer").select_option("deny")
    new.get_by_role("button", name="Review").click()
    ui.confirm("register", "Ask the decision hook https://decide.example.net/iof", "to deny the change")
    ui.heading("New decision hook")
    secret = page.locator("code")
    expect(secret).to_contain_text("whsec_")
    ui.shot("new-hook", mask=[secret])

    page.get_by_role("link", name="Back to decision hooks").click()
    expect(ui.row("2000 ms")).to_contain_text("deny")
    ui.shot("hook-listed")

    row = ui.row("2000 ms")
    row.get_by_text("Change", exact=True).click()
    row.get_by_label("timeout in ms").fill("500")
    row.get_by_label("With no answer").select_option("allow")
    row.get_by_role("button", name="Review").click()
    ui.confirm("change", "A change waits 500 ms")
    expect(ui.row("500 ms")).to_contain_text("allow")

    page.get_by_role("button", name="Remove").click()
    ui.confirm("remove", "Remove the decision hook 1")
    expect(page.get_by_role("main")).to_contain_text("No decision hooks yet.")


def test_a_denied_change(ui, seeded, watch):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    hook = {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"}
    ui.server.api("POST", "/v1/decision-hooks", hook)
    ui.sign_in()
    page = ui.page
    setting = ui.row("fast-boot").locator("form").filter(has=page.get_by_label("Setting"))
    setting.get_by_label("Setting").select_option("on")
    setting.get_by_role("button", name="Review").click()
    watch.expect_refusal(f"{ui.server.url}/ui/flags/fast-boot/change")
    ui.confirm("set", "Set fast-boot on for all devices.")
    ui.heading("Not done")
    main = page.get_by_role("main")
    expect(main).to_contain_text("the decision hook 1 (https://127.0.0.1:1) gave no decision (")
    expect(main).to_contain_text("and its rule for that is to deny")
    ui.shot("denied")

    ui.visit("Flags")
    expect(ui.row("fast-boot").get_by_role("cell").nth(2)).to_have_text("—")
