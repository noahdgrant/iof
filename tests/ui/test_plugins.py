"""Plugins: an install admin installs one from its file, which declares what it needs, grants
it, sets it, turns it on, sees what it says of itself and what its calls used, is refused an
install over the install's maximum, and removes it."""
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


def test_plugins(ui, seeded, component, watch):
    ui.sign_in()
    page = ui.page
    ada = next(person for person in seeded.api("GET", "/v1/people")["people"] if person["name"] == "Ada Admin")
    seeded.api("PUT", f"/v1/people/{ada['id']}/install-admin", {"install_admin": True})
    page.reload()
    ui.visit("Plugins")
    ui.shot("no-plugins")

    # Installing takes no name and no numbers: the plugin declares both.
    page.get_by_label("component file").set_input_files(component)
    page.get_by_role("button", name="Review").click()
    ui.confirm("install-declared", "under the name it declares", "the memory it declares")
    ui.heading("Plugins")
    expect(ui.row("example")).to_contain_text("asks for 64 MiB and 500 ms per call")
    ui.shot("installed-declared")

    # A second copy goes under another name, and a name already installed is refused.
    page.get_by_label("name", exact=True).fill("example")
    page.get_by_label("component file").set_input_files(component)
    page.get_by_role("button", name="Review").click()
    watch.expect_refusal(f"{ui.server.url}/ui/change", 409)
    ui.confirm("install-taken", "Install the plugin under the name example")
    ui.heading("Not done")
    expect(page.get_by_role("main")).to_contain_text("a plugin named \"example\" is already installed")
    expect(page.get_by_role("main")).to_contain_text("--as <name>")
    ui.shot("name-taken")
    ui.visit("Plugins")
    page.get_by_label("name", exact=True).fill("watch")
    page.get_by_label("component file").set_input_files(component)
    page.get_by_role("button", name="Review").click()
    ui.confirm("install", "Install the plugin under the name watch", "the memory it declares", "off and granted nothing")
    ui.heading("Plugin watch")
    main = page.get_by_role("main")
    expect(main).to_contain_text("State: off")
    expect(main).to_contain_text("asks for 64 MiB and 500 ms per call")
    expect(main).to_contain_text("held to 64 MiB and 500 ms per call")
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

    # What its calls used is beside its limits, on the page and in the list.
    expect(main).to_contain_text("So far its calls used: peak memory")
    ui.visit("Plugins")
    expect(ui.row("watch")).to_contain_text("asks for 64 MiB and 500 ms per call")
    expect(ui.row("watch")).to_contain_text("slowest call")
    ui.shot("usage")
    page.get_by_role("link", name="watch", exact=True).click()
    ui.heading("Plugin watch")

    # The install's maximum, 128 MiB, refuses a plugin held to more.
    ui.visit("Plugins")
    page.get_by_label("name", exact=True).fill("heavy")
    page.get_by_label("component file").set_input_files(component)
    page.get_by_label("memory limit in bytes").fill("268435456")
    page.get_by_role("button", name="Review").click()
    watch.expect_refusal(f"{ui.server.url}/ui/change", 400)
    ui.confirm("install-heavy", "Install the plugin under the name heavy, held to 268435456 bytes of memory")
    ui.heading("Not done")
    expect(main).to_contain_text("the plugin's memory limit of 268435456 bytes, which was asked for, passes this install's maximum of 134217728 bytes")
    ui.shot("over-the-maximum")
    ui.visit("Plugins")
    expect(page.get_by_role("link", name="heavy")).to_have_count(0)
    page.get_by_role("link", name="watch", exact=True).click()
    ui.heading("Plugin watch")

    page.get_by_role("button", name="Turn off").click()
    ui.confirm("turn-off", "Turn off the plugin watch")
    expect(main).to_contain_text("State: off")
    page.get_by_role("button", name="Remove").click()
    ui.confirm("remove", "Remove the plugin watch")
    expect(ui.row("example")).to_be_visible()
    page.get_by_role("link", name="example", exact=True).click()
    page.get_by_role("button", name="Remove").click()
    ui.confirm("remove-declared", "Remove the plugin example")
    expect(main).to_contain_text("No plugins yet.")
