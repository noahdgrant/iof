"""The plugins page and a plugin's page of the web application (design/ui.md, "Pages"). The
changes are the install's, so they are read from its change log."""
import pytest
from playwright.sync_api import expect

from people import ADMIN
from server import Server
from source import Forge, Publisher

KEY = "RWQBAgMEBQYHCAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g"
PRINT = "ae216c2ef5247a3782c135efa279a3e4cdc61094270f5d2be58c6204b7a612c9"


@pytest.fixture
def forge(tmp_path):
    running = Forge(tmp_path)
    yield running
    running.close()


@pytest.fixture
def server(tmp_path, forge):
    """A server whose calls to GitHub reach `forge`."""
    running = Server(tmp_path, {"HTTPS_PROXY": forge.url, "NO_PROXY": "127.0.0.1,localhost"})
    yield running
    running.close()


def open_plugins(app):
    """Signs in as an install admin, at the plugins."""
    app.sign_in()
    app.install_admin(ADMIN)
    app.open("plugins")
    app.heading("Plugins")
    app.settle()


def trust(app, publisher, name="acme"):
    body = {"name": name, "key": publisher.key, "fingerprint": publisher.fingerprint}
    app.server.api("POST", "/v1/publishers", body)


def install(app, component, name=None, **given):
    """Opens the dialog on a file, fills it in and leaves it open."""
    app.button("Install").click()
    dialog = app.dialog()
    dialog.get_by_label("Component").set_input_files(component)
    if name:
        dialog.get_by_label("Name").fill(name)
    for label, value in given.items():
        dialog.get_by_label(label).fill(value)
    return dialog


def section(app, title):
    return app.page.get_by_role("region", name=title, exact=True)


def edit(app, title):
    section(app, title).get_by_role("button", name="Edit").click()
    return app.dialog()


def describes(box, text):
    """That `box` is marked wrong and described by `text`, which a screen reader reads with it."""
    expect(box).to_have_attribute("aria-invalid", "true")
    expect(box).to_have_accessible_description(text)


@pytest.mark.changes(
    "POST /v1/plugins",
    "PUT /v1/plugins/{name}/grant",
    "PUT /v1/plugins/{name}/settings",
    "PUT /v1/plugins/{name}/enabled",
    "DELETE /v1/plugins/{name}",
)
def test_a_plugin_is_installed_granted_set_up_run_and_removed(app, seeded, component):
    open_plugins(app)
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("No plugins yet.")
    app.check("no-plugins")

    # A busy machine can take longer over a call than the plugin asks for.
    dialog = install(app, component, Time="5000")
    expect(dialog).to_contain_text("Unsigned: nothing shows who made this file.")
    app.check("install")
    app.confirm("Install")
    # It opens, off and granted nothing, so that it can be granted what it needs next.
    app.heading("example")
    expect(main).to_contain_text("Counts events, asks a group for reports when a flag is disabled, and can freeze changes")
    expect(section(app, "Limits")).to_contain_text("Memory64 MiB64 MiBNo call yet")
    expect(section(app, "Component")).to_contain_text("Unsigned")
    assert app.installed_log("install_plugin")[0] == "Ada Admin"
    app.check("installed")

    edit(app, "Grant")
    dialog.get_by_label("default").check()
    dialog.get_by_label("Role").select_option("operator")
    dialog.get_by_label("Only the devices of some groups").check()
    # Limited to groups and none named is not every device.
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    describes(dialog.get_by_label("Groups, one a line"), "Name at least one group.")
    dialog.get_by_label("Groups, one a line").fill("lab\n")
    dialog.get_by_label("Only the flags it owns").check()
    dialog.get_by_label("flag.disabled").check()
    dialog.get_by_label("Storage").fill("64 KB")
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    describes(dialog.get_by_label("Storage"), "Type a size above 0 in KiB, MiB, GiB or bytes, such as 64 MiB.")
    app.check("grant-unreadable-size")
    dialog.get_by_label("Storage").fill("64 KiB")
    expect(dialog.get_by_label("Storage")).not_to_have_attribute("aria-invalid", "true")
    dialog.get_by_label("A clock and timers").check()
    dialog.get_by_label("Hosts").fill("not a host")
    dialog.get_by_label("Asked before").select_option("deny")
    # A field source's numbers have no default: none is filled in.
    dialog.get_by_label("Its projects' field source").check()
    expect(dialog.get_by_role("button", name="Save")).to_be_disabled()
    describes(dialog.get_by_label("Most a check-in waits"), "Give a whole number from 1: IoF sets no default")
    dialog.get_by_label("Most a check-in waits").fill("800")
    dialog.get_by_label("Most calls at once").fill("4")
    grant = f"{app.server.url}/api/v1/plugins/example/grant"
    app.watch.expect_refusal(grant, 400)
    dialog.get_by_role("button", name="Save").click()
    expect(dialog.get_by_role("alert")).to_have_text('"not a host" is not a host or a host:port')
    app.check("grant-refused")
    dialog.get_by_label("Hosts").fill("api.example.net\ntickets.example.net:8443")
    app.confirm("Save")
    granted = section(app, "Grant")
    for says in [
        "Projectsdefault",
        "Roleoperator, only the groups lab, only the flags it owns",
        "Storage64 KiB",
        "Clock and timersYes",
        "api.example.net, tickets.example.net:8443",
        "Asked before changes in default, which are refused while it has failed",
        "Asked for device field values at check-ins in default, which wait up to 800 ms, with at most 4 at once",
        "flag.disabled",
    ]:
        expect(granted).to_contain_text(says)
    by, detail = app.installed_log("set_plugin_grant")
    assert (by, detail["name"]) == ("Ada Admin", "example")

    edit(app, "Settings")
    dialog.get_by_label("group").fill("lab")
    app.check("settings")
    app.confirm("Save")
    expect(section(app, "Settings")).to_contain_text("grouplab")
    expect(section(app, "Settings")).to_contain_text("freezeNot set")
    assert app.installed_log("set_plugin_settings")[1]["settings"] == ["group"]

    app.button("Turn on").click()
    expect(dialog).to_contain_text("It runs in default, with the role operator, only the groups lab, only the flags it owns.")
    expect(dialog).to_contain_text("It may call api.example.net, tickets.example.net:8443.")
    expect(dialog).to_contain_text("It is unsigned: nothing shows who made it.")
    expect(dialog).to_contain_text("Asked before changes in default, which are refused while it has failed.")
    app.check("turn-on")
    app.confirm("Turn on")
    expect(main).to_contain_text("Running")
    assert app.installed_log("set_plugin_enabled")[1] == {"name": "example", "enabled": True}

    # The page reads what it says of itself again, and what its calls used.
    seeded.api("PUT", "/v1/flags/new-ui/disable")
    expect(section(app, "Status")).to_contain_text("last eventflag.disabled", timeout=30_000)
    expect(section(app, "Limits")).not_to_contain_text("No call yet")
    app.check("running")

    app.page.get_by_role("navigation", name="Breadcrumb").get_by_role("link", name="Plugins").click()
    app.heading("Plugins")
    expect(app.row("example")).to_contain_text("RunningUnsigned")
    app.check("plugins")
    app.page.get_by_role("link", name="example").click()

    # As a hook it refuses a change once it is told to.
    edit(app, "Settings")
    expect(dialog).to_contain_text("Saving starts it again.")
    dialog.get_by_label("freeze").select_option("true")
    app.confirm("Save")

    app.button("Turn off").click()
    expect(dialog.get_by_role("button", name="Cancel")).to_be_focused()
    expect(dialog).to_contain_text("It can no longer refuse a change.")
    app.check("turn-off")
    app.confirm("Turn off")
    expect(app.button("Turn on")).to_be_visible()
    assert app.installed_log("set_plugin_enabled")[1] == {"name": "example", "enabled": False}

    app.button("Delete").click()
    app.check("remove")
    app.confirm("Delete")
    app.heading("Plugins")
    expect(app.page.get_by_role("heading", name="Plugins", exact=True)).to_be_focused()
    expect(main).to_contain_text("No plugins yet.")
    assert app.installed_log("delete_plugin")[0] == "Ada Admin"


@pytest.mark.changes("PUT /v1/plugins/{name}/limits")
def test_a_plugins_limits_are_the_ones_it_asks_for_until_others_are_given(app, seeded, component):
    open_plugins(app)
    plugins = f"{app.server.url}/api/v1/plugins"

    # The install's maximum is 128 MiB.
    dialog = install(app, component, name="heavy", **{"Memory": "256 MiB"})
    app.watch.expect_refusal(plugins, 400)
    dialog.get_by_role("button", name="Install").click()
    expect(dialog.get_by_role("alert")).to_contain_text("passes this install's maximum of 134217728 bytes")
    app.check("over-the-maximum")
    dialog.get_by_label("Memory").fill("64 MB")
    dialog.get_by_label("Time").fill("2s")
    expect(dialog.get_by_role("button", name="Install")).to_be_disabled()
    describes(dialog.get_by_label("Memory"), "Type a size above 0 in KiB, MiB, GiB or bytes, such as 64 MiB.")
    describes(dialog.get_by_label("Time"), "Type the milliseconds alone, as a whole number above 0.")
    app.check("unreadable-limits")
    dialog.get_by_label("Time").fill("")
    dialog.get_by_label("Memory").fill("96 MiB")
    app.confirm("Install")
    app.heading("heavy")
    limits = section(app, "Limits")
    expect(limits).to_contain_text("Memory96 MiB64 MiB")
    expect(limits).to_contain_text("Time500 ms500 ms")

    edit(app, "Limits")
    expect(dialog.get_by_label("Memory")).to_have_value("96 MiB")
    # It is off, so nothing starts.
    expect(dialog).not_to_contain_text("starts it again")
    dialog.get_by_label("Memory").fill("")
    dialog.get_by_label("Time").fill("1")
    app.check("limits")
    app.confirm("Save")
    expect(limits).to_contain_text("Memory64 MiB64 MiB")
    expect(limits).to_contain_text("Time1 ms500 ms")
    by, detail = app.installed_log("set_plugin_limits")
    assert (by, detail["name"]) == ("Ada Admin", "heavy")

    # A name already installed is refused where it was typed.
    app.open("plugins")
    app.heading("Plugins")
    app.settle()
    install(app, component, name="heavy")
    app.watch.expect_refusal(plugins, 409)
    dialog.get_by_role("button", name="Install").click()
    expect(dialog.get_by_role("alert")).to_contain_text('a plugin named "heavy" is already installed')


def test_a_form_says_that_what_it_replaces_changed_meanwhile(app, seeded, component):
    open_plugins(app)
    install(app, component)
    app.confirm("Install")
    app.heading("example")
    for title, path, change in [
        ("Grant", "grant", {"projects": ["default"], "role": "viewer"}),
        ("Settings", "settings", {"settings": {"group": "lab"}}),
        ("Limits", "limits", {"call_timeout_ms": 400}),
    ]:
        dialog = edit(app, title)
        app.settle()
        expect(dialog).not_to_contain_text("changed since")
        seeded.api("PUT", f"/v1/plugins/example/{path}", change)
        expect(dialog).to_contain_text("changed since you opened it", timeout=15_000)
        app.check(f"{path}-changed-meanwhile")
        dialog.get_by_role("button", name="Cancel").click()


def test_a_file_that_is_gone_is_said_to_be_and_not_sent(app, seeded, component, tmp_path):
    open_plugins(app)
    chosen = tmp_path / "chosen.wasm"
    chosen.write_bytes(component.read_bytes())
    dialog = install(app, chosen)
    chosen.unlink()
    dialog.get_by_role("button", name="Install").click()
    expect(dialog.get_by_role("alert")).to_have_text("The file chosen.wasm can't be read. Choose it again.")
    app.check("file-gone")
    assert seeded.api("GET", "/v1/plugins")["plugins"] == []
    dialog.get_by_label("Component").set_input_files(component)
    app.confirm("Install")
    app.heading("example")


def test_a_plugin_that_failed_says_why_and_is_run_again(app, seeded, component):
    open_plugins(app)
    install(app, component, **{"Memory": "64 KiB"})
    # Less memory than it starts with, so no call of it can run.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/plugins", 400)
    app.dialog().get_by_role("button", name="Install").click()
    expect(app.dialog().get_by_role("alert")).to_contain_text("memory")
    app.dialog().get_by_label("Memory").fill("")
    app.confirm("Install")
    app.heading("example")
    seeded.api("PUT", "/v1/plugins/example/limits", {"memory_bytes": 65536})
    seeded.api("PUT", "/v1/plugins/example/enabled", {"enabled": True})
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("It was stopped", timeout=30_000)
    expect(main).to_contain_text("it passed its memory limit of 65536 bytes")
    app.check("failed")
    app.open("plugins")
    expect(app.row("example")).to_contain_text("Failed")
    app.settle()
    app.check("failed-in-the-list")
    app.page.get_by_role("link", name="example").click()

    edit(app, "Limits")
    expect(app.dialog()).to_contain_text("Saving starts it again.")
    app.dialog().get_by_label("Memory").fill("")
    app.confirm("Save")
    expect(main).to_contain_text("Running")
    seeded.api("PUT", "/v1/plugins/example/grant", {"projects": [], "hosts": ["api.example.net"]})
    seeded.api("PUT", "/v1/plugins/example/limits", {"memory_bytes": 65536})
    app.button("Run again").click(timeout=30_000)
    expect(app.dialog()).to_contain_text("it is granted no project")
    expect(app.dialog()).to_contain_text("It may call api.example.net.")
    app.confirm("Run again")
    expect(app.page.get_by_role("heading", name="example", exact=True)).to_be_focused()
    by, detail = app.installed_log("set_plugin_enabled")
    assert (by, detail["enabled"]) == ("Ada Admin", True)


@pytest.mark.changes("POST /v1/publishers", "DELETE /v1/publishers/{name}")
def test_a_plugin_comes_from_a_url_signed_by_a_trusted_publisher(app, seeded, component, source, tmp_path):
    open_plugins(app)
    dialog, acme, built = app.dialog(), Publisher(), component.read_bytes()
    signature = acme.sign(built, "example", "1.2.0")
    url = source.publish("/example.wasm", built, signature)
    main = app.page.get_by_role("main")
    expect(main).to_contain_text("No publisher is trusted yet.")

    app.button("Install").click()
    dialog.get_by_label("A URL or a release").check()
    dialog.get_by_label("https URL").fill(url)
    app.watch.expect_refusal(f"{app.server.url}/api/v1/plugins", 400)
    dialog.get_by_role("button", name="Install").click()
    expect(dialog.get_by_role("alert")).to_contain_text("untrusted key")
    app.check("untrusted-key")
    dialog.get_by_role("button", name="Cancel").click()

    # The key is trusted once its fingerprint has been shown.
    app.button("Add").click()
    dialog.get_by_label("Name").fill("acme")
    dialog.get_by_label("Public key").fill("not a key")
    expect(dialog).to_contain_text("That is not a minisign public key.")
    expect(dialog.get_by_role("button", name="Trust")).to_be_disabled()
    dialog.get_by_label("Public key").fill(acme.key)
    expect(dialog).to_contain_text(acme.fingerprint)
    expect(dialog).to_contain_text("Any plugin signed with this key can then be installed from a URL or a release.")
    app.check("trust")
    app.confirm("Trust")
    trusted = app.page.get_by_role("table", name="Trusted publishers", exact=True)
    expect(trusted).to_contain_text(f"acme{acme.fingerprint}")
    assert app.installed_log("add_publisher") == ("Ada Admin", {"name": "acme", "fingerprint": acme.fingerprint})

    app.button("Install").click()
    dialog.get_by_label("A URL or a release").check()
    dialog.get_by_label("https URL").fill(url)
    app.confirm("Install")
    app.heading("example")
    origin = section(app, "Component")
    for says in ["Version1.2.0", "Publisheracme", f"Installed from{url}", acme.fingerprint]:
        expect(origin).to_contain_text(says)
    # A URL has no versions to update to.
    expect(app.button("Upgrade")).to_have_count(0)

    # A file can carry its signature.
    signed = tmp_path / "example.wasm.minisig"
    signed.write_text(signature)
    app.open("plugins")
    app.heading("Plugins")
    app.settle()
    install(app, component, name="signed")
    expect(dialog).to_contain_text("Unsigned: nothing shows who made this file.")
    dialog.get_by_label("Its signature").set_input_files(signed)
    expect(dialog).not_to_contain_text("Unsigned")
    app.confirm("Install")
    app.heading("signed")
    expect(origin).to_contain_text("Publisheracme")
    expect(origin).to_contain_text("Installed fromA file")

    app.page.get_by_role("navigation", name="Breadcrumb").get_by_role("link", name="Plugins").click()
    app.change("acme", "Remove")
    dialog.get_by_role("button", name="Remove").click()
    expect(dialog).to_contain_text("It signed example, signed, which stay installed.")
    app.check("publisher-removed")
    dialog.get_by_role("button", name="Done").click()
    expect(app.page.get_by_role("heading", name="Plugins", exact=True)).to_be_focused()
    expect(app.row("example")).to_contain_text("acme, no longer trusted")
    app.page.get_by_role("link", name="example").click()
    app.button("Turn on").click()
    expect(dialog).to_contain_text("It was signed by acme, who is no longer trusted.")
    assert app.installed_log("remove_publisher")[0] == "Ada Admin"


def test_a_publisher_is_shown_by_the_fingerprint_the_server_has(app, seeded):
    open_plugins(app)
    app.button("Add").click()
    app.dialog().get_by_label("Name").fill("acme")
    app.dialog().get_by_label("Public key").fill(KEY)
    expect(app.dialog()).to_contain_text(PRINT)
    app.confirm("Trust")
    app.change("acme", "Remove")
    # It signed nothing here, so there is nothing more to say.
    app.confirm("Remove")
    expect(app.page.get_by_role("main")).to_contain_text("No publisher is trusted yet.")
    # Its table went with it.
    expect(app.page.get_by_role("heading", name="Plugins", exact=True)).to_be_focused()

    trust(app, Publisher(), "northwind")
    trust(app, Publisher(), "acme")
    app.settle()
    app.page.reload()
    app.change("acme", "Remove")
    app.confirm("Remove")
    expect(app.button("Actions for northwind")).to_be_visible()
    expect(app.page.get_by_role("region", name="Table")).to_be_focused()


@pytest.mark.changes("POST /v1/plugins/{name}/upgrade")
def test_a_plugin_from_a_release_is_updated(app, seeded, component, source, forge):
    open_plugins(app)
    dialog, acme, next_key, built = app.dialog(), Publisher(), Publisher(), component.read_bytes()
    trust(app, acme)
    trust(app, next_key, "acme-2027")

    def release(version, publisher):
        signature = publisher.sign(built, "example", version)
        forge.release(source, "acme/watch", version, "example", built, signature)

    release("1.0.0", acme)
    app.button("Install").click()
    dialog.get_by_label("A URL or a release").check()
    dialog.get_by_label("https URL").fill("github:acme/watch@1.0.0")
    app.check("install-release")
    app.confirm("Install")
    app.heading("example")
    origin = section(app, "Component")
    expect(origin).to_contain_text("Version1.0.0")

    app.button("Upgrade").click()
    expect(dialog).to_contain_text("Takes the newest release after version 1.0.0 of acme/watch.")
    expect(dialog).to_contain_text("The release must be signed by acme, the publisher of this version, unless you choose another.")
    app.watch.expect_refusal(f"{app.server.url}/api/v1/plugins/example/upgrade", 400)
    dialog.get_by_role("button", name="Upgrade").click()
    expect(dialog.get_by_role("alert")).to_contain_text("1.0.0")
    app.check("nothing-newer")
    release("1.1.0", acme)
    app.confirm("Upgrade")
    expect(origin).to_contain_text("Version1.1.0")
    by, detail = app.installed_log("upgrade_plugin")
    assert (by, detail["version"]) == ("Ada Admin", "1.1.0")

    # A publisher's new key is followed only when the person names it.
    release("1.2.0", next_key)
    app.button("Upgrade").click()
    dialog.get_by_role("button", name="Upgrade").click()
    expect(dialog.get_by_role("alert")).to_be_visible()
    dialog.get_by_label("Signed by").select_option(next_key.fingerprint)
    app.confirm("Upgrade")
    expect(origin).to_contain_text("Version1.2.0")
    expect(origin).to_contain_text("Publisheracme-2027")


def test_only_an_install_admin_is_offered_plugins(app, seeded):
    app.sign_in(ADMIN)
    main = app.page.get_by_role("main")
    for path, heading in [("plugins", "Plugins"), ("plugins/example", "example")]:
        app.open(path)
        app.heading(heading)
        expect(main).to_contain_text("Only install admins can see plugins.")
        expect(main.get_by_role("button")).to_have_count(0)
        expect(app.page.get_by_role("link", name="Plugins", exact=True)).to_have_count(1 if path == "plugins/example" else 0)
    app.check("not-an-install-admin")
