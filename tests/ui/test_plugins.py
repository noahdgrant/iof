"""Plugins: an install admin installs one from its file, grants it, sets it, turns it on,
sees what it says of itself and removes it."""
import subprocess

import pytest
from playwright.sync_api import expect

from server import REPOSITORY


@pytest.fixture(scope="session")
def component():
    """The example plugin, built as the plugin guide says."""
    workspace = REPOSITORY / "server/plugins"
    subprocess.run(
        ["cargo", "build", "--release", "--target", "wasm32-wasip2", "--locked"],
        cwd=workspace,
        check=True,
    )
    return workspace / "target/wasm32-wasip2/release/iof_plugin_example.wasm"


def test_plugins(ui, seeded, component):
    ui.sign_in()
    page = ui.page
    ada = next(person for person in seeded.api("GET", "/v1/people")["people"] if person["name"] == "Ada Admin")
    seeded.api("PUT", f"/v1/people/{ada['id']}/install-admin", {"install_admin": True})
    page.reload()
    ui.visit("Plugins")
    ui.shot("no-plugins")

    page.get_by_label("name", exact=True).fill("watch")
    page.get_by_label("component file").set_input_files(component)
    page.get_by_label("memory limit in bytes").fill("33554432")
    page.get_by_label("time limit of a call in ms").fill("5000")
    page.get_by_role("button", name="Review").click()
    ui.confirm("install", "Install the plugin watch", "off and granted nothing")
    ui.heading("Plugin watch")
    main = page.get_by_role("main")
    expect(main).to_contain_text("State: off")
    ui.shot("installed")

    grant = page.locator("form").filter(has=page.get_by_label("role, or empty for none"))
    grant.get_by_label("projects, one a line").fill("default")
    grant.get_by_label("role, or empty for none").fill("operator")
    grant.get_by_label("flag.killed").check()
    grant.get_by_label("storage in bytes, or empty for none").fill("65536")
    grant.get_by_role("button", name="Review").click()
    ui.confirm("grant", "Grant the plugin watch exactly this")

    settings = page.locator("form").filter(has=page.get_by_label("freeze"))
    settings.get_by_label("group").fill("lab")
    settings.get_by_role("button", name="Review").click()
    ui.confirm("settings", "Give the plugin watch these settings, and no others: group.")

    page.get_by_role("button", name="Turn on").click()
    ui.confirm("turn-on", "Turn on the plugin watch")
    expect(main).to_contain_text("State: running")

    # The server runs it within a second or so; the page is read until it has.
    seeded.api("PUT", "/v1/flags/new-ui/kill")
    heard = page.get_by_role("row").filter(has_text="last event")
    for _ in range(50):
        page.reload()
        if heard.count():
            break
        page.wait_for_timeout(200)
    expect(heard).to_contain_text("flag.killed")
    ui.shot("status")

    page.get_by_role("button", name="Turn off").click()
    ui.confirm("turn-off", "Turn off the plugin watch")
    expect(main).to_contain_text("State: off")
    page.get_by_role("button", name="Remove").click()
    ui.confirm("remove", "Remove the plugin watch")
    expect(main).to_contain_text("No plugins yet.")
