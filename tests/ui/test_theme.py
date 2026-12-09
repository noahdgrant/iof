"""The light and dark switch in the top bar: the choice is kept across pages and visits."""
import re

from playwright.sync_api import expect


def test_the_theme_switch_is_remembered(ui, seeded):
    ui.sign_in()
    page = ui.page
    html, sheet = page.locator("html"), page.locator("main")

    page.get_by_role("button", name="Dark").click()
    ui.heading("Flags")
    expect(html).to_have_class("dark")
    expect(sheet).to_have_css("background-color", "rgb(22, 29, 36)")
    expect(page.get_by_role("button", name="Dark")).to_have_attribute("aria-pressed", "true")

    ui.visit("Devices")
    expect(html).to_have_class("dark")
    page.reload()
    expect(html).to_have_class("dark")

    page.get_by_role("button", name="Light").click()
    ui.heading("Devices")
    expect(html).to_have_class("light")
    expect(sheet).to_have_css("background-color", "rgb(255, 255, 255)")

    page.get_by_role("button", name="Auto").click()
    ui.heading("Devices")
    expect(html).not_to_have_class(re.compile("dark|light"))
