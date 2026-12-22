"""The decision hooks page of the web application (design/ui.md, "Pages"), and what a hook
that refuses a change shows whoever asked for it."""
import re

import pytest
from playwright.sync_api import expect

from people import VIEWER

URL = "https://decide.example.net/iof"


def sign_in(app, **options):
    app.sign_in(path="decision-hooks", heading="Decision hooks", **options)


@pytest.mark.changes("POST /v1/decision-hooks", "PUT /v1/decision-hooks/{id}", "DELETE /v1/decision-hooks/{id}")
def test_a_decision_hook_is_registered_opened_changed_and_removed(app, seeded):
    sign_in(app)
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("No decision hooks yet.")
    app.check("no-hooks")

    app.button("Register").click()
    dialog = app.dialog()
    register = dialog.get_by_role("button", name="Register")
    dialog.get_by_label("URL").fill(URL)
    # Neither the timeout nor the rule has a default.
    timeout, rule = dialog.get_by_label("How long"), dialog.get_by_label("With no answer")
    expect(timeout).to_have_value("")
    expect(rule).to_have_value("")
    timeout.fill("60000")
    expect(register).to_be_disabled()
    rule.select_option("deny")
    timeout.fill("2s")
    expect(register).to_be_disabled()
    expect(timeout).to_have_attribute("aria-invalid", "true")
    expect(timeout).to_have_accessible_description("Type the milliseconds alone, as a whole number above 0.")
    app.check("unreadable-time")
    timeout.fill("60000")
    expect(dialog).to_contain_text("Nothing can be turned on while the service is down. A change waits up to 60,000 ms.")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/decision-hooks", 400)
    register.click()
    expect(dialog.get_by_role("alert")).to_contain_text("request timeout")
    app.check("register-refused")
    timeout.fill("2000")
    register.click()

    secret = dialog.get_by_label("Value")
    expect(secret).to_have_value(re.compile(r"whsec_\S{20,}"))
    value = secret.input_value()
    dialog.get_by_role("button", name="Done").click()
    expect(app.dialog()).to_have_count(0)
    row = app.row(URL)
    expect(row).to_contain_text("ID 1")
    expect(row).to_contain_text("2,000 msRefuse the change")
    assert value not in app.page.content()
    by, detail = app.logged("create_decision_hook")
    assert (by, detail["timeout_ms"], detail["on_no_answer"]) == ("Ada Admin", 2000, "deny")
    app.check("hooks")
    # A row has no menu of changes: its page has them.
    expect(app.page.get_by_role("button", name=f"Actions for {URL}")).to_have_count(0)

    app.open_row(URL, "decide.example.net/iof")
    facts = app.page.get_by_role("main")
    expect(facts).to_contain_text("2,000 ms")
    expect(facts).to_contain_text("Refuse the change")
    expect(facts).to_contain_text("Turning a flag off, lowering its percentage, or narrowing its limits")
    app.check("hook-page")
    app.button("Edit").click()
    expect(dialog.get_by_label("URL")).to_have_value(URL)
    expect(timeout).to_have_value("2000")
    expect(rule).to_have_value("deny")
    timeout.fill("500")
    rule.select_option("allow")
    app.check("edit")
    app.confirm("Save")
    expect(facts).to_contain_text("500 ms")
    expect(facts).to_contain_text("Allow the change")
    by, detail = app.logged("edit_decision_hook")
    assert (by, detail["timeout_ms"], detail["on_no_answer"]) == ("Ada Admin", 500, "allow")

    app.button("Delete").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    app.check("remove")
    app.confirm("Delete")
    # Its page is gone with it, so the list takes its place.
    app.heading("Decision hooks")
    expect(main).to_contain_text("No decision hooks yet.")
    assert app.logged("delete_decision_hook")[0] == "Ada Admin"


def test_the_form_says_that_the_hook_changed_meanwhile(app, seeded):
    hook = {"url": URL, "timeout_ms": 2000, "on_no_answer": "deny"}
    other = "https://tickets.example.net/iof"
    for url in [URL, other]:
        seeded.api("POST", "/v1/decision-hooks", {**hook, "url": url})
    sign_in(app)
    dialog = app.dialog()
    app.open_row(URL, "decide.example.net/iof")
    app.button("Edit").click()
    dialog.get_by_label("URL").fill("https://decide.example.net/new")
    app.settle()
    expect(dialog).not_to_contain_text("changed since")
    seeded.api("PUT", "/v1/decision-hooks/1", {**hook, "timeout_ms": 500})
    expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
    expect(dialog.get_by_label("URL")).to_have_value("https://decide.example.net/new")
    app.check("changed-meanwhile")
    dialog.get_by_role("button", name="Cancel").click()

    # Opened again, it starts from the hook as it is now.
    app.button("Edit").click()
    expect(dialog.get_by_label("How long")).to_have_value("500")
    dialog.get_by_role("button", name="Cancel").click()

    app.button("Delete").click()
    app.confirm("Delete")
    app.heading("Decision hooks")
    expect(app.row(other)).to_be_visible()


def test_a_change_a_hook_refuses_says_why_in_its_confirmation(app, seeded):
    # Nothing listens on port 1, so the hook gives no answer and its rule decides.
    seeded.api("POST", "/v1/decision-hooks", {"url": "https://127.0.0.1:1/iof", "timeout_ms": 2000, "on_no_answer": "deny"})
    app.sign_in()
    app.page.get_by_role("switch", name="fast-boot on").click()
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/fast-boot/settings/all")
    app.dialog().get_by_role("button", name="Turn on").click()
    refused = app.dialog().get_by_role("alert")
    expect(refused).to_contain_text("the decision hook 1 (https://127.0.0.1:1) gave no decision (")
    expect(refused).to_contain_text("and its rule for that is to deny")
    app.check("change-refused")
    app.dialog().get_by_role("button", name="Cancel").click()
    expect(app.page.get_by_role("switch", name="fast-boot on")).not_to_be_checked()
    assert app.logged("deny_change")[0] == "Ada Admin"


def test_only_a_project_admin_is_offered_decision_hooks(app, seeded):
    seeded.api("POST", "/v1/decision-hooks", {"url": URL, "timeout_ms": 2000, "on_no_answer": "deny"})
    app.sign_in(VIEWER)
    for role in ["viewer", "editor"]:
        app.give(VIEWER, role)
        app.open("decision-hooks")
        app.heading("Decision hooks")
        main = app.page.get_by_role("main")
        expect(main).to_contain_text("Only the project's admins")
        expect(main.get_by_role("button")).to_have_count(0)
        expect(app.page.get_by_role("link", name="Decision hooks")).to_have_count(0)
        # Nor is its page, which holds nothing of the hook.
        app.open("decision-hooks/1")
        app.heading("Decision hook 1")
        expect(main).to_contain_text("Only the project's admins")
        expect(main).not_to_contain_text(URL)
        expect(main.get_by_role("button")).to_have_count(0)
    app.check("not-an-admin")


def test_a_decision_hook_the_project_does_not_have_says_so(app, seeded):
    app.sign_in(path="decision-hooks/99", heading="Decision hook 99")
    expect(app.page.get_by_role("main")).to_contain_text("This project has no decision hook 99.")
