"""Signing in with the identity provider and out again."""
from playwright.sync_api import expect

from conftest import ADMIN


def test_sign_in_and_out(ui):
    ui.page.goto(f"{ui.server.url}/ui/flags")
    ui.heading("Sign in")
    ui.shot("sign-in")
    ui.server.provider.person = ADMIN
    ui.page.get_by_role("link", name="Sign in").click()
    ui.heading("Flags")
    ui.watch.settle(ui.page)
    ui.page.goto(f"{ui.server.url}/ui/flags")
    expect(ui.page.get_by_role("banner")).to_contain_text("Ada Admin (admin)")
    expect(ui.page.get_by_role("main")).to_contain_text("No flags yet.")
    ui.shot("signed-in-no-flags")
    ui.page.get_by_role("button", name="Sign out").click()
    ui.heading("Sign in")
    ui.shot("signed-out")
