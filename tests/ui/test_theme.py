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
    expect(sheet).to_have_css("background-color", "rgb(28, 29, 32)")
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


def test_the_top_bar_shows_the_logo_that_suits_the_theme(ui, seeded):
    ui.sign_in()
    page = ui.page
    light = page.locator("header.topbar img[src='/ui/logo-light.svg']")
    dark = page.locator("header.topbar img[src='/ui/logo-dark.svg']")

    expect(light).to_be_visible()
    expect(dark).to_be_hidden()
    ui.shot("logo-light-theme")

    page.get_by_role("button", name="Dark").click()
    ui.heading("Flags")
    expect(dark).to_be_visible()
    expect(light).to_be_hidden()
    ui.shot("logo-dark-theme")

    # The images load, and the tab's icon is served.
    assert dark.evaluate("img => img.naturalWidth") > 0
    icon = page.request.get(f"{ui.server.url}/ui/favicon.ico")
    assert icon.ok and icon.headers["content-type"] == "image/x-icon"
    expect(page.locator("link[rel=icon]")).to_have_attribute("href", "/ui/favicon.ico")


def test_a_browser_that_prefers_dark_shows_the_dark_logo_with_no_choice_made(ui, seeded):
    page = ui.page
    page.emulate_media(color_scheme="dark")
    # The sign-in page has no theme switch, so only the browser's preference decides.
    page.goto(f"{ui.server.url}/ui/sign-in")
    dark = page.locator("img[src='/ui/logo-dark.svg']")
    light = page.locator("img[src='/ui/logo-light.svg']")
    expect(dark).to_be_visible()
    expect(light).to_be_hidden()
